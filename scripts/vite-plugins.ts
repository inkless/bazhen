// The web dev server's own plugins, which `apps/web/vite.config.ts` puts in front of its page.

import { createHash } from "node:crypto";
import { readFileSync } from "node:fs";
import { readdir, readFile, rm, writeFile } from "node:fs/promises";
import { homedir } from "node:os";
import { dirname, join, relative, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { promisify } from "node:util";
import { gzip } from "node:zlib";
import { filesHash } from "@bazhen/protocol/id";
import type { Plugin, ProxyOptions } from "vite";
import { answer, refuseUpgrade, servesHere } from "./vite-loopback.ts";
import { isClosedSocketError } from "./vite-proxy-log.ts";

/**
 * Serves this machine's own browser only (`servesHere`) on `port`, WebSocket upgrades included:
 * Vite's HMR socket answers module requests too. Its middleware runs before other plugins', after
 * Vite's own host and CORS checks.
 */
export const loopbackOnly = (port: number): Plugin => ({
  name: "bazhen:loopback-only",
  apply: "serve",
  enforce: "pre",
  configureServer(server) {
    server.httpServer?.prependListener("upgrade", (req, socket) => {
      if (!servesHere(req.headers, port)) refuseUpgrade(req, socket);
    });
    server.middlewares.use((req, res, next) => answer(req.headers, res, port, next));
  },
});

/**
 * Vite's CLI closes the dev server on SIGTERM only, so Ctrl-C killed it and `make dev`
 * reported it failed. This closes it the same way on SIGINT, saying which server stopped. A
 * restarted server adds its own handler, so each one removes its handler when it closes.
 */
export const closeOnSigint = (name: string): Plugin => ({
  name: "bazhen:close-on-sigint",
  apply: "serve",
  configureServer(server) {
    const close = () =>
      void server.close().then(
        () => {
          console.log(`${name} stopped`);
          process.exit(process.exitCode ?? 0);
        },
        () => process.exit(1),
      );
    process.once("SIGINT", close);
    server.httpServer?.once("close", () => process.off("SIGINT", close));
  },
});

/**
 * Drops the two stack traces Vite's proxy prints when a terminal stream ends mid-write
 * (`isClosedSocketError`). It filters Vite's own logger in place: a `customLogger` would replace
 * it, and with it `logLevel` and `clearScreen`.
 */
export const quietClosedSockets = (): Plugin => ({
  name: "bazhen:quiet-closed-sockets",
  apply: "serve",
  configResolved({ logger }) {
    const error = logger.error.bind(logger);
    logger.error = (msg, options) => {
      if (!isClosedSocketError(msg, options)) error(msg, options);
    };
  },
});

/** The protocol's published files, with no slash at the end, as a watcher names a folder. */
const SCHEMA_DIR = join(fileURLToPath(import.meta.url), "../../packages/protocol/schema");

/**
 * The protocol a build speaks: the hash of the files `cargo xtask schema` publishes from the Rust
 * protocol into `packages/protocol/schema/`, read afresh each call. A client and a daemon with
 * different ids may not read each other's messages, so a client compares its own with the daemon's
 * and asks to reload or restart. The Rust crates hash the same files, so both sides agree on it.
 */
export async function protocolId(dir = SCHEMA_DIR): Promise<string> {
  const names = (await readdir(dir)).filter((name) => name.endsWith(".json"));
  const files = names.map(async (name) => [name, await readFile(join(dir, name), "utf8")] as const);
  return filesHash(Object.fromEntries(await Promise.all(files)));
}

const PROTOCOL_ID = "virtual:bazhen/protocol-id";
/** How long the schema's files rest before the page is told: `make schema` writes them all. */
const SCHEMA_RESTS_MS = 200;

/**
 * `virtual:bazhen/protocol-id`: the protocol id of the schema in `dir`, which the page is built
 * against. The dev server reads it again when the schema changes: with the id the server started
 * with, the page would ask to reload for ever once the daemon restarted on an edit.
 */
export const protocolIdentity = (dir = SCHEMA_DIR): Plugin => {
  const resolved = `\0${PROTOCOL_ID}`;
  return {
    name: "bazhen:protocol-id",
    configureServer(dev) {
      let resting: NodeJS.Timeout | undefined;
      const reload = () => {
        const page = dev.moduleGraph.getModuleById(resolved);
        if (page !== undefined) dev.reloadModule(page).catch(() => undefined);
      };
      dev.watcher.add(dir);
      dev.watcher.on("all", (_event, file) => {
        if (dirname(file) !== dir) return;
        clearTimeout(resting);
        resting = setTimeout(reload, SCHEMA_RESTS_MS);
      });
    },
    resolveId: (id) => (id === PROTOCOL_ID ? resolved : undefined),
    async load(id) {
      if (id !== resolved) return undefined;
      return `export default ${JSON.stringify(await protocolId(dir))};`;
    },
  };
};

/**
 * Leaves out of a build the modules whose import is one of `imports`: parts of a package it only
 * loads for what this app never asks of it, which would ship all the same.
 */
export const leaveOut = (imports: ReadonlySet<string>): Plugin => {
  const nothing = "\0bazhen:left-out";
  return {
    name: "bazhen:leave-out",
    apply: "build",
    enforce: "pre",
    resolveId: (id) => (imports.has(id) ? nothing : undefined),
    load: (id) => (id === nothing ? "export {};" : undefined),
  };
};

/** The folder of the package a module is of, or null for one of this repository's. */
export const packageOf = (module: string): string | null =>
  /^\0?(.*\/node_modules\/(?:@[^/]+\/)?[^/]+)\//.exec(module)?.[1] ?? null;

/** What the build names the licences it ships. */
export const LICENCES = "licences.txt";

/** A package's name, version and licence, with its licence's text if it comes with one. */
async function licenceOf(folder: string): Promise<string> {
  const made: unknown = JSON.parse(await readFile(join(folder, "package.json"), "utf8"));
  const [name, version, licence = "no licence named"] = ["name", "version", "license"].map(
    (key): unknown => Reflect.get(Object(made), key),
  );
  const files = (await readdir(folder)).filter((file) => /^(?:licen[cs]e|notice)\b/i.test(file));
  const texts = await Promise.all(
    files.toSorted().map((file) => readFile(join(folder, file), "utf8")),
  );
  return [`${String(name)} ${String(version)} (${String(licence)})`, ...texts].join("\n\n").trim();
}

/** Ships, as `LICENCES`, the licence of each package with code in the build, as they ask. */
export const shipLicences = (): Plugin => ({
  name: "bazhen:licences",
  apply: "build",
  async generateBundle(_options, bundle) {
    const modules = Object.values(bundle).flatMap((out) =>
      out.type === "chunk" ? out.moduleIds : [],
    );
    const folders = new Set(modules.flatMap((module) => packageOf(module) ?? []));
    const licences = await Promise.all([...folders].map(licenceOf));
    const source = `${[...new Set(licences)].toSorted().join(`\n\n${"-".repeat(80)}\n\n`)}\n`;
    this.emitFile({ type: "asset", fileName: LICENCES, source });
  },
});

/** The build's file that names it, which the daemon reads and says in its health. */
export const BUILD_ID = "build-id";

/**
 * Names the build, in its page's `bazhen-build` meta and in the file `BUILD_ID`, so an open page can
 * tell that the daemon has come to serve another. The name is the hash of the page, which names every
 * script and style by its content, so a checkout built again unchanged keeps its name. The dev server has none:
 * it changes an open page by itself.
 */
export const buildIdentity = (): Plugin => {
  let id = "";
  return {
    name: "bazhen:build-id",
    apply: "build",
    transformIndexHtml: {
      order: "post",
      handler(html) {
        id = createHash("sha256").update(html).digest("hex");
        const attrs = { name: "bazhen-build", content: id };
        return [{ tag: "meta", attrs, injectTo: "head" }];
      },
    },
    generateBundle: {
      // After the page is made, which Vite does in this hook of its own.
      order: "post",
      handler() {
        if (id === "") this.error("the build made no page to name it by");
        this.emitFile({ type: "asset", fileName: BUILD_ID, source: `${id}\n` });
      },
    },
  };
};

/** A pack's first line, which crates/bazhen-daemon/src/web/packed.rs reads: its format's version. */
const PACK_VERSION = "bazhen page 1";

const gzipped = promisify(gzip);

/** The files under `dir`, in the order of their paths from it, each part of one after a `/`. */
async function filesUnder(dir: string): Promise<string[]> {
  const entries = await readdir(dir, { recursive: true, withFileTypes: true });
  return entries
    .filter((entry) => entry.isFile())
    .map((entry) => relative(dir, join(entry.parentPath, entry.name)).replaceAll("\\", "/"))
    .toSorted();
}

/**
 * Packs the build into one file beside its folder, `dist.pack` for `dist`, for a daemon that carries
 * its page in its own program. It isn't in the folder, all of which the daemon of a checkout serves.
 * A line says the format, one for each file its packed size and its path, an empty one ends them,
 * and the files follow in that order, each gzipped. The pack of the build before goes first, so one
 * that fails leaves none that a daemon could take for its own.
 */
export const packBuild = (): Plugin => {
  let dist = "";
  return {
    name: "bazhen:pack-build",
    apply: "build",
    configResolved({ root, build }) {
      dist = resolve(root, build.outDir);
    },
    async buildStart() {
      await rm(`${dist}.pack`, { force: true });
    },
    async writeBundle() {
      const names = await filesUnder(dist);
      const files = await Promise.all(
        names.map(async (name) => gzipped(await readFile(join(dist, name)), { level: 9 })),
      );
      const entries = names.map((name, i) => `${files[i]?.length} ${name}`);
      const head = Buffer.from(`${[PACK_VERSION, ...entries].join("\n")}\n\n`);
      await writeFile(`${dist}.pack`, Buffer.concat([head, ...files]));
    },
  };
};

/**
 * The daemon's port in the environment `env`: the one named, else the one a first start kept, where
 * `crates/bazhen-daemon/src/port.rs` keeps it, else 7900. One that only `config.toml` names isn't
 * known here.
 */
function daemonPort(env: NodeJS.ProcessEnv): string {
  if (env.BAZHEN_PORT) return env.BAZHEN_PORT;
  const states = env.XDG_STATE_HOME?.startsWith("/")
    ? env.XDG_STATE_HOME
    : join(homedir(), ".local/state");
  const state = env.BAZHEN_HOME ? join(env.BAZHEN_HOME, "state") : join(states, "bazhen");
  try {
    return readFileSync(join(state, "port"), "utf8").trim();
  } catch {
    return "7900";
  }
}

const daemonAt = (env: NodeJS.ProcessEnv) => `http://127.0.0.1:${daemonPort(env)}`;

/**
 * The proxy to the daemon that runs in the environment `env`. A browser pairs through it as it does
 * at the daemon's own address. Each request asks for the port again: `make dev` starts this server
 * before a daemon that starts for the first time has chosen one.
 */
export function daemonProxy(env: NodeJS.ProcessEnv): Record<string, ProxyOptions> {
  // What the proxy sends to is read from the options it was made with, which `configure` is given;
  // `bypass`, which runs before each request, is given a copy.
  let made: ProxyOptions | undefined;
  return {
    "/v1": {
      target: daemonAt(env),
      changeOrigin: true,
      ws: true,
      configure: (_proxy, options) => {
        made = options;
      },
      bypass: () => {
        if (made) made.target = daemonAt(env);
        return undefined;
      },
    },
  };
}
