// The web dev server as make runs it, its own config and plugins included, in front of a stub
// daemon: what it refuses must never reach the daemon, over HTTP or as a WebSocket.

import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { request, createServer, type Server } from "node:http";
import { tmpdir } from "node:os";
import type { Duplex } from "node:stream";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { afterAll, beforeAll, describe, expect, it } from "vitest";
import { daemonProxy, protocolId, protocolIdentity } from "./vite-plugins.ts";

type Vite = typeof import("../apps/web/node_modules/vite/dist/node/index.js");
type DevServer = Awaited<ReturnType<Vite["createServer"]>>;
type Plugin = import("../apps/web/node_modules/vite/dist/node/index.js").Plugin;

/** The web app's folder, and the variable its config reads its dev server's port from. */
const APPS = [
  { server: "the web dev server", app: "web", portVariable: "BAZHEN_WEB_PORT" },
] as const;
const LAN = "192.168.1.20";
const STOP_MS = 5000;
/**
 * How many ports the dev server is started on before a taken one fails the suite: another test can
 * bind the port drawn for it before the dev server does.
 */
const PORT_TRIES = 3;

/** Whether `module` is Vite's Node API: what the web app's own vite exports. */
const isVite = (module: unknown): module is Vite =>
  typeof module === "object" &&
  module !== null &&
  "createServer" in module &&
  "resolveConfig" in module &&
  "createLogger" in module;

/**
 * Turns dependency pre-bundling off, after every plugin has asked for its own (arrays given to
 * `createServer` would be merged with theirs). No check here needs it, and a build can outlive
 * `close()`, still writing to its cache as teardown removes it.
 */
const noPrebundling: Plugin = {
  name: "test:no-prebundling",
  enforce: "post",
  configResolved({ environments }) {
    for (const { optimizeDeps } of Object.values(environments)) {
      optimizeDeps.noDiscovery = true;
      optimizeDeps.include = [];
    }
  },
};

/**
 * The variables `make dev` runs the dev server with, which its config reads as it loads. The test
 * runner's own are put back once the server has stopped.
 */
function setEnv(vars: Record<string, string | undefined>): Record<string, string | undefined> {
  const before: Record<string, string | undefined> = {};
  for (const [name, value] of Object.entries(vars)) {
    before[name] = process.env[name];
    if (value === undefined) delete process.env[name];
    else process.env[name] = value;
  }
  return before;
}

function listen(server: Server): Promise<number> {
  return new Promise((resolve) =>
    server.listen(0, "127.0.0.1", () => {
      const address = server.address();
      resolve(typeof address === "object" && address !== null ? address.port : 0);
    }),
  );
}

async function freePort(): Promise<number> {
  const server = createServer();
  const port = await listen(server);
  await new Promise((resolve) => server.close(resolve));
  return port;
}

/** A GET's status and body, with the Host header given. */
function fetchAs(port: number, path: string, host: string): Promise<[number, string]> {
  return new Promise((resolve) => {
    const req = request({ host: "127.0.0.1", port, path, headers: { host } }, (res) => {
      let body = "";
      res.on("data", (d: Buffer) => (body += d.toString()));
      res.on("end", () => resolve([res.statusCode ?? 0, body]));
    });
    req.on("error", () => resolve([0, ""]));
    req.end();
  });
}

const get = async (port: number, path: string, host: string) =>
  (await fetchAs(port, path, host))[0];

/** A GET from this machine's own browser: the status, and the headers that forbid framing. */
function pageAs(port: number, path: string, dest: string): Promise<string[]> {
  return new Promise((resolve) => {
    const headers = { host: `127.0.0.1:${port}`, "sec-fetch-dest": dest };
    const req = request({ host: "127.0.0.1", port, path, headers }, (res) => {
      res.resume();
      resolve([
        String(res.statusCode),
        String(res.headers["content-security-policy"]),
        String(res.headers["x-frame-options"]),
      ]);
    });
    req.on("error", () => resolve([]));
    req.end();
  });
}

/** A WebSocket upgrade: "upgraded", "answered <status>", or "closed" with no answer. */
function upgrade(port: number, path: string, host: string): Promise<string> {
  return new Promise((resolve) => {
    const req = request({
      host: "127.0.0.1",
      port,
      path,
      headers: {
        host,
        connection: "Upgrade",
        upgrade: "websocket",
        "sec-websocket-version": "13",
        "sec-websocket-key": "dGhlIHNhbXBsZSBub25jZQ==",
        "sec-websocket-protocol": "vite-hmr",
      },
    });
    req.on("upgrade", (_res, socket) => {
      socket.destroy();
      resolve("upgraded");
    });
    req.on("response", (res) => {
      res.resume();
      resolve(`answered ${res.statusCode ?? 0}`);
    });
    req.on("error", () => resolve("closed"));
    req.end();
  });
}

/** Opens a terminal stream as this machine's browser, which then reads none of its output. */
function openStream(port: number): Promise<Duplex> {
  return new Promise((resolve, reject) => {
    const req = request({
      host: "127.0.0.1",
      port,
      path: "/v1/terminals/term_1/stream",
      headers: {
        host: `127.0.0.1:${port}`,
        connection: "Upgrade",
        upgrade: "websocket",
        "sec-websocket-version": "13",
        "sec-websocket-key": "dGhlIHNhbXBsZSBub25jZQ==",
      },
    });
    req.on("upgrade", (_res, socket) => {
      socket.pause();
      resolve(socket);
    });
    req.on("response", () => reject(new Error("the stream was answered, not upgraded")));
    req.on("error", reject);
    req.end();
  });
}

/**
 * Waits until this dev server, not some other process that took the port, answers this machine
 * with its page.
 */
async function ready(port: number, stderr: () => string) {
  const deadline = Date.now() + 30_000;
  for (;;) {
    const [status, body] = await fetchAs(port, "/", `127.0.0.1:${port}`);
    if (status === 200 && body.includes("/@vite/client")) return;
    if (Date.now() > deadline) throw new Error(`the web dev server didn't start: ${stderr()}`);
    await new Promise((resolve) => setTimeout(resolve, 200));
  }
}

const makefile = readFileSync(new URL("../Makefile", import.meta.url), "utf8");

/** The recipe lines of the Makefile's `rule`. */
function recipe(rule: string): string {
  const lines = makefile.split("\n");
  const at = lines.findIndex((line) => line.startsWith(`${rule}:`));
  if (at < 0) throw new Error(`the Makefile has no ${rule}`);
  const after = lines.slice(at + 1);
  return after
    .slice(
      0,
      after.findIndex((line) => !line.startsWith("\t")),
    )
    .join("\n");
}

/** The apps `make dev` starts a dev server of, by their folders. */
const startedApps = () =>
  recipe("dev")
    .split(/\s+/)
    .filter((word) => word.endsWith("-dev"))
    .flatMap((rule) => [...recipe(rule).matchAll(/cd apps\/(\w+) /g)].map((m) => m[1]));

/** The dev servers' ports `make daemon-dev` has the daemon trust with none named. */
const trustedPorts = () =>
  [...recipe("daemon-dev").matchAll(/BAZHEN_\w+_PORT:-(\d+)/g)].map((m) => Number(m[1]));

/** The Vite that `app` runs. */
async function viteOf(app: string): Promise<Vite> {
  const entry = new URL(`../apps/${app}/node_modules/vite/dist/node/index.js`, import.meta.url);
  const loaded: unknown = await import(entry.href);
  if (!isVite(loaded)) throw new Error(`${app}'s vite isn't Vite's Node API`);
  return loaded;
}

/** The port `app`'s dev server listens on with its variable unset. */
async function defaultPort(app: string): Promise<number> {
  const before = setEnv(Object.fromEntries(APPS.map((a) => [a.portVariable, undefined])));
  try {
    const root = fileURLToPath(new URL(`../apps/${app}/`, import.meta.url));
    const { resolveConfig } = await viteOf(app);
    const configFile = join(root, "vite.config.ts");
    return (await resolveConfig({ root, configFile }, "serve")).server.port;
  } finally {
    setEnv(before);
  }
}

describe("make dev with no variables set", () => {
  it("starts the one app whose port its daemon trusts", async () => {
    expect({
      started: startedApps(),
      trusted: trustedPorts(),
      port: await defaultPort("web"),
    }).toEqual({ started: ["web"], trusted: [6227], port: 6227 });
  });
});

describe.each(APPS)("$server", ({ app, portVariable }) => {
  const web = fileURLToPath(new URL(`../apps/${app}/`, import.meta.url));
  const vite = new URL(`../apps/${app}/node_modules/vite/dist/node/index.js`, import.meta.url).href;
  /** What reached the stub daemon behind the dev server's proxy. */
  const reached: string[] = [];
  const daemon = createServer((req, res) => {
    reached.push(`GET ${req.url ?? ""}`);
    res.end("{}");
  });
  let streamsEnded = 0;
  let streamsBackedUp = 0;
  daemon.on("upgrade", (req, socket) => {
    reached.push(`upgrade ${req.url ?? ""}`);
    if (!req.url?.startsWith("/v1/terminals/")) {
      socket.destroy();
      return;
    }
    // A terminal stream: it accepts, then writes output non-stop, as a busy terminal does.
    socket.on("error", () => {});
    socket.write(
      "HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\n\r\n",
    );
    const output = Buffer.alloc(16 * 1024, "x");
    let backedUp = false;
    const write = () => {
      while (socket.writable && socket.write(output));
      if (!socket.writable) return;
      if (!backedUp) streamsBackedUp++;
      backedUp = true;
      socket.once("drain", write);
    };
    write();
    // The proxy ends its side once the browser's has gone, and has handled any error by then.
    socket.on("end", () => {
      streamsEnded++;
      socket.destroy();
    });
  });
  const cache = mkdtempSync(join(tmpdir(), "bz-vite-cache-"));
  let port = 0;
  let server: DevServer | undefined;
  let runnerEnv: Record<string, string | undefined> = {};
  // What the dev server logs as an error, which `make dev` shows on its terminal.
  let stderr = "";

  beforeAll(async () => {
    const daemonPort = await listen(daemon);
    runnerEnv = setEnv({
      // As `make dev` runs it, not as the test runner it runs in.
      NODE_ENV: "development",
      BAZHEN_PORT: String(daemonPort),
      [portVariable]: undefined,
    });
    const loaded: unknown = await import(vite);
    if (!isVite(loaded)) throw new Error(`${vite} isn't Vite's Node API`);
    const { createLogger, createServer: createDevServer } = loaded;
    // The config's own filter wraps this logger's `error` as it wraps the one Vite would make.
    const logger = createLogger("error", { allowClearScreen: false });
    logger.error = (msg) => {
      stderr += `${msg}\n`;
    };
    // The repository's own config, but a cache of the test's own: a `make dev` running alongside
    // uses the default one. The config reads its port as it loads, so each port tried is a dev
    // server of its own.
    for (let tried = 1; ; tried++) {
      port = await freePort();
      setEnv({ [portVariable]: String(port) });
      const started = await createDevServer({
        root: web,
        configFile: join(web, "vite.config.ts"),
        cacheDir: cache,
        clearScreen: false,
        customLogger: logger,
        plugins: [noPrebundling],
      });
      try {
        await started.listen();
        server = started;
        break;
      } catch (error) {
        await started.close();
        const taken = error instanceof Error && error.message === `Port ${port} is already in use`;
        if (!taken || tried === PORT_TRIES) throw error;
      }
    }
    const optimizing = Object.values(server.environments).filter((e) => e.depsOptimizer);
    if (optimizing.length > 0) {
      const names = optimizing.map((e) => e.name).join(", ");
      throw new Error(`dependency pre-bundling is still on (depsOptimizer in ${names})`);
    }
    await ready(port, () => stderr);
  }, 40_000);

  afterAll(async () => {
    const stopping = server?.close();
    await Promise.race([stopping, new Promise((resolve) => setTimeout(resolve, STOP_MS))]);
    setEnv(runnerEnv);
    await new Promise((resolve) => daemon.close(resolve));
    rmSync(cache, { recursive: true, force: true });
  }, STOP_MS + 5000);

  it("refuses another host's requests before they reach the source or the daemon", async () => {
    const statuses = [await get(port, "/", `${LAN}:${port}`)];
    statuses.push(await get(port, "/v1/health", `${LAN}:${port}`), await get(port, "/@fs/", LAN));
    // This machine's own request, after them, is the one the daemon sees.
    statuses.push(await get(port, "/v1/health", `127.0.0.1:${port}`));
    expect({ statuses, reached }).toEqual({
      statuses: [403, 403, 403, 200],
      reached: ["GET /v1/health"],
    });
  });

  it("refuses another host's WebSockets, the HMR socket's included, and proxies none", async () => {
    reached.splice(0);
    const refused = [
      await upgrade(port, "/v1/events?lan", `${LAN}:${port}`),
      await upgrade(port, "/?lan", `${LAN}:${port}`),
    ];
    await upgrade(port, "/v1/events?own", `127.0.0.1:${port}`);
    await expect.poll(() => reached.includes("upgrade /v1/events?own")).toBe(true);
    // A refused upgrade the proxy still opened could land after this machine's own; it is given
    // a moment to, since what is checked is that none arrives at all.
    await new Promise((resolve) => setTimeout(resolve, 300));
    expect({ refused, reached }).toEqual({
      refused: ["closed", "closed"],
      reached: ["upgrade /v1/events?own"],
    });
  });

  it("forbids framing, and refuses a page another page embeds", async () => {
    const forbidden = ["frame-ancestors 'none'", "DENY"];
    expect({
      topLevel: await pageAs(port, "/", "document"),
      script: await pageAs(port, "/src/main.tsx", "script"),
      framed: await pageAs(port, "/", "iframe"),
    }).toEqual({
      topLevel: ["200", ...forbidden],
      script: ["200", ...forbidden],
      framed: ["403", ...forbidden],
    });
  });

  it("prints nothing when a terminal stream's browser goes while the daemon still writes", async () => {
    const from = stderr.length;
    const drops = 5;
    for (let i = 1; i <= drops; i++) {
      const stream = await openStream(port);
      // Output unread when the tab goes makes the browser's close a reset, as closing a busy
      // terminal's tab does.
      await expect.poll(() => streamsBackedUp).toBe(i);
      stream.destroy();
    }
    await expect.poll(() => streamsEnded).toBe(drops);
    // A hang-up the daemon gives during the handshake still prints, and once it has, so has
    // anything the dev server wrote before it.
    await upgrade(port, "/v1/events?hang-up", `127.0.0.1:${port}`);
    await expect.poll(() => stderr.slice(from)).toContain("socket hang up");
    expect(stderr.slice(from)).not.toMatch(/(read|write) (EPIPE|ECONNRESET)/);
  });
});

/** A daemon that answers each request with `name`, and hangs up on each stream. */
const daemonNamed = async (name: string) => {
  const server = createServer((_req, res) => res.end(name));
  const upgraded: string[] = [];
  server.on("upgrade", (req, socket) => {
    upgraded.push(req.url ?? "");
    socket.destroy();
  });
  return { server, upgraded, port: await listen(server) };
};

describe("the proxy with no port named", () => {
  it("goes to the daemon's usual port where none is kept", () => {
    const home = join(tmpdir(), "bz-no-such-home");
    expect(daemonProxy({ BAZHEN_HOME: home })["/v1"]?.target).toBe("http://127.0.0.1:6226");
  });

  it("goes to the port the daemon kept, one it chose after this server started too", async () => {
    const home = mkdtempSync(join(tmpdir(), "bz-kept-port-"));
    const kept = join(home, "state", "port");
    mkdirSync(join(home, "state"));
    const [one, other] = [await daemonNamed("one"), await daemonNamed("other")];
    // Kept from the start: with none, the proxy goes to 6226, which may be somebody's Bazhen.
    writeFileSync(kept, `${one.port}\n`);
    const at = await freePort();
    const { createServer: createDevServer } = await viteOf("web");
    const server = await createDevServer({
      root: home,
      configFile: false,
      cacheDir: join(home, "cache"),
      logLevel: "silent",
      server: { host: "127.0.0.1", port: at, proxy: daemonProxy({ BAZHEN_HOME: home }) },
      plugins: [noPrebundling],
    });
    try {
      await server.listen();
      const ask = () => fetchAs(at, "/v1/health", `127.0.0.1:${at}`);
      const first = await ask();
      writeFileSync(kept, `${other.port}\n`);
      expect([first, await ask()]).toEqual([
        [200, "one"],
        [200, "other"],
      ]);
      writeFileSync(kept, `${one.port}\n`);
      await upgrade(at, "/v1/events", `127.0.0.1:${at}`);
      expect([one.upgraded, other.upgraded]).toEqual([["/v1/events"], []]);
    } finally {
      await server.close();
      await Promise.all([one, other].map((d) => new Promise((resolve) => d.server.close(resolve))));
      rmSync(home, { recursive: true, force: true });
    }
  });
});

describe("the page's protocol id", () => {
  it("is the changed schema's, without a restart, once a file of the schema changes", async () => {
    // Apart from the root, which vite watches by itself.
    const root = mkdtempSync(join(tmpdir(), "bz-page-"));
    const schema = mkdtempSync(join(tmpdir(), "bz-schema-"));
    const role = join(schema, "Role.json");
    writeFileSync(role, '{ "type": "string" }');
    const { createServer: createDevServer } = await viteOf("web");
    const server = await createDevServer({
      root,
      configFile: false,
      cacheDir: join(root, "cache"),
      logLevel: "error",
      server: { middlewareMode: true, ws: false },
      plugins: [protocolIdentity(schema), noPrebundling],
    });
    const served = async () => (await server.transformRequest("virtual:bazhen/protocol-id"))?.code;
    try {
      const before = await protocolId(schema);
      expect(await served()).toContain(before);
      const change = () => writeFileSync(role, '{ "type": "integer" }');
      change();
      const after = await protocolId(schema);
      expect(after).not.toBe(before);
      // A change made before the watcher has the file goes unseen, so it is made again each time,
      // far enough apart for the plugin to see the files rest.
      const changed = () => {
        change();
        return served();
      };
      await expect.poll(changed, { interval: 500, timeout: 10_000 }).toContain(after);
    } finally {
      await server.close();
      rmSync(root, { recursive: true, force: true });
      rmSync(schema, { recursive: true, force: true });
    }
  });
});
