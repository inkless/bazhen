// What draws charts, as the web app takes it: a worker with the whole library in it, one file the
// app reads as text, and the closed frame's page that runs it (apps/web's charts/). Vite's own way to
// import a worker isn't used, as its dev server has one load its parts by their addresses, and a
// worker in that frame may load nothing.
import { createHash } from "node:crypto";
import { fileURLToPath } from "node:url";
import { type Plugin, build } from "vite";
import { BROKEN } from "../apps/web/src/screens/task-files/charts/relay.ts";

const CHARTS = fileURLToPath(
  new URL("../apps/web/src/screens/task-files/charts/", import.meta.url),
);
const DRAWER = "virtual:bazhen/chart-drawer";
const ENTRY = "virtual:bazhen/chart-entry";
/** Where the dev server serves the library. */
const DEV_ADDRESS = "/@bazhen/chart-drawer.js";

const from = (module: string) => JSON.stringify(`${CHARTS}${module}`);
/** The library's worker: all it does is draw what it is asked for. */
const WORKER = `import { serve } from ${from("drawing.ts")};
serve({
  hear: (heard) => { self.onmessage = ({ data }) => heard(data); },
  say: (said) => self.postMessage(said),
});`;

/** Takes `names` from a worker, wherever they are inherited from. */
const without = (names: readonly string[]) =>
  `for (const name of ${JSON.stringify(names)})
  for (let from = self; from !== null; from = Object.getPrototypeOf(from)) delete from[name];
`;
/** Comes before the library in its worker: what draws keeps nothing and starts nothing. */
const FIRST = without(["caches", "Worker", "BroadcastChannel"]);
/** The relay's worker, which starts the library's within it. */
const RELAY = `import { relay } from ${from("relay.ts")};
relay(
  {
    hear: (heard) => { self.onmessage = ({ data }) => heard(data); },
    say: (said) => self.postMessage(said),
  },
  (library, heard, failed) => {
    const blob = new Blob([${JSON.stringify(FIRST)}, library], { type: "text/javascript" });
    const worker = new Worker(URL.createObjectURL(blob));
    ${without(["Worker"])}
    worker.onmessage = ({ data }) => heard(data);
    worker.onmessageerror = failed;
    worker.onerror = failed;
    return { ask: (ask) => worker.postMessage(ask), end: () => worker.terminate() };
  },
);`;
/** `code` as a string in a script between tags, where no `<` may stand that could be one of a tag. */
const quoted = (code: string) => JSON.stringify(code).replaceAll("<", "\\u003c");
/**
 * The frame's script: it starts the relay, whose script is `code`, and passes on what it and the app
 * say. It hears the app alone. Both workers inherit its policy, as a blob's do.
 */
const frameOf = (
  code: string,
) => `const blob = new Blob([${quoted(code)}], { type: "text/javascript" });
const relay = new Worker(URL.createObjectURL(blob));
relay.onmessage = ({ data }) => parent.postMessage(data, "*");
relay.onerror = () => parent.postMessage(${JSON.stringify(BROKEN)}, "*");
addEventListener("message", ({ source, data }) => { if (source === parent) relay.postMessage(data); });`;

/** Mermaid's drawing in characters, for a terminal: a tenth of the library, never asked for. */
const noCharacters: Plugin = {
  name: "bazhen:no-character-charts",
  enforce: "pre",
  resolveId: (id) => (/(?:^|\/)ascii(?:\/|\.js$|$)/.test(id) ? "\0none" : undefined),
  load: (id) =>
    id === "\0none"
      ? { code: "export default {};", syntheticNamedExports: true, moduleSideEffects: false }
      : undefined,
};

/** The script `entry`, whole in one file, and the modules in it. */
async function bundled(entry: string): Promise<{ code: string; modules: readonly string[] }> {
  const made = await build({
    configFile: false,
    publicDir: false,
    logLevel: "error",
    plugins: [
      noCharacters,
      {
        name: "bazhen:chart-entry",
        enforce: "pre",
        resolveId: (id) => (id === ENTRY ? `\0${ENTRY}` : undefined),
        load: (id) => (id === `\0${ENTRY}` ? entry : undefined),
      },
    ],
    build: {
      write: false,
      minify: true,
      target: "es2023",
      modulePreload: false,
      rolldownOptions: { input: ENTRY, output: { format: "iife", codeSplitting: false } },
    },
  });
  const outputs = [made].flat().flatMap((one) => ("output" in one ? one.output : []));
  const [chunk, ...more] = outputs;
  if (chunk?.type !== "chunk" || more.length > 0)
    throw new Error("a chart's script isn't one file");
  return { code: chunk.code, modules: chunk.moduleIds };
}

/** The frame's page: the one script it runs is `code`, by its hash, and only a worker from a blob. */
function pageOf(code: string): string {
  const hash = createHash("sha256").update(code).digest("base64");
  const policy = `default-src 'none'; script-src 'sha256-${hash}'; worker-src blob:`;
  return (
    `<!doctype html><meta http-equiv="Content-Security-Policy" content="${policy}">` +
    `<script>${code}</script>`
  );
}

/**
 * `virtual:bazhen/chart-drawer`: the library's `address` and the frame's `html`. `modules` are those in
 * the library, once a build has it, whose licences a build ships with its own chunks'.
 */
export function chartDrawer(): Plugin & { readonly modules: ReadonlySet<string> } {
  const modules = new Set<string>();
  let isBuild = false;
  let library: ReturnType<typeof bundled> | undefined;
  const once = () => (library ??= bundled(WORKER));
  return {
    name: "bazhen:chart-drawer",
    modules,
    configResolved({ command }) {
      isBuild = command === "build";
    },
    configureServer(server) {
      server.middlewares.use(DEV_ADDRESS, (_request, response, next) => {
        once().then(({ code }) => {
          response.setHeader("content-type", "text/javascript");
          response.end(code);
        }, next);
      });
    },
    resolveId: (id) => (id === DRAWER ? `\0${DRAWER}` : undefined),
    async load(id) {
      if (id !== `\0${DRAWER}`) return undefined;
      const html = pageOf(frameOf((await bundled(RELAY)).code));
      let address = DEV_ADDRESS;
      if (isBuild) {
        const { code: source, modules: all } = await once();
        for (const one of all) modules.add(one);
        const hash = createHash("sha256").update(source).digest("hex").slice(0, 8);
        const fileName = `assets/charts-library-${hash}.js`;
        this.emitFile({ type: "asset", fileName, source });
        address = `/${fileName}`;
      }
      return `export const address = ${JSON.stringify(address)}; export const html = ${JSON.stringify(html)};`;
    },
  };
}
