// What draws charts, as a build ships it and as the dev server serves it.
import { createHash } from "node:crypto";
import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { runInNewContext } from "node:vm";
import { afterAll, beforeAll, describe, expect, it } from "vitest";
import { build, createServer } from "vite";
import { chartDrawer } from "./chart-drawer.ts";
import { pageFailures } from "./page-check.ts";
import { type PageFiles, unpacked } from "./page-pack.ts";
import { LICENCES, packBuild, shipLicences } from "./vite-plugins.ts";

const scratch = mkdtempSync(join(tmpdir(), "chart-drawer-"));
afterAll(() => rmSync(scratch, { recursive: true, force: true }));

const bytesOf = (bytes: Uint8Array = new Uint8Array()) => bytes;
const hashOf = (bytes?: Uint8Array) =>
  createHash("sha256").update(bytesOf(bytes)).digest("hex").slice(0, 8);
/** The address of the library in the module that `code` is. */
const addressIn = (code = "") => /"(\/@bazhen\/[^"]+)"/.exec(code)?.[1] ?? "none";
const text = (bytes: Uint8Array | undefined) => new TextDecoder().decode(bytes);

/** A small app that loads what draws charts only when asked to, built and packed as the web app is. */
async function built(): Promise<PageFiles> {
  mkdirSync(scratch, { recursive: true });
  writeFileSync(
    join(scratch, "index.html"),
    '<!doctype html><script type="module" src="/main.js"></script>',
  );
  writeFileSync(
    join(scratch, "main.js"),
    'globalThis.later = () => import("virtual:bazhen/chart-drawer");',
  );
  const charts = chartDrawer();
  const outDir = join(scratch, "dist");
  await build({
    configFile: false,
    root: scratch,
    logLevel: "silent",
    plugins: [charts, shipLicences(charts.modules), packBuild()],
    build: { outDir, emptyOutDir: true },
  });
  return unpacked(readFileSync(`${outDir}.pack`));
}

let page: PageFiles = new Map();
beforeAll(async () => {
  page = await built();
}, 120_000);

/** The frame's page, as the module the app imports gives it. */
async function framePage(): Promise<string> {
  const server = await createServer({
    configFile: false,
    root: scratch,
    cacheDir: join(scratch, "cache"),
    logLevel: "silent",
    server: { middlewareMode: true, ws: false },
    plugins: [chartDrawer()],
  });
  try {
    const { html } = await server.ssrLoadModule("virtual:bazhen/chart-drawer");
    return String(html);
  } finally {
    await server.close();
  }
}

const nobody = () => {};

/** The frame's script run between stand-ins for its app and its worker, and what each was told. */
function framed(html: string) {
  const app: unknown[] = [];
  const relay: unknown[] = [];
  const scripts: string[] = [];
  let heard: (event: { source: unknown; data: unknown }) => void = nobody;
  const parent = { postMessage: (said: unknown) => app.push(said) };
  class Worker {
    postMessage = (told: unknown) => relay.push(told);
  }
  const workers: (Worker & { onmessage?: (event: object) => void; onerror?: () => void })[] = [];
  const [, script = ""] = html.split("<script>");
  runInNewContext(script.slice(0, script.indexOf("</script>")), {
    parent,
    addEventListener: (_: string, hears: typeof heard) => (heard = hears),
    Blob: function Made(parts: string[]) {
      scripts.push(parts.join(""));
    },
    URL: { createObjectURL: () => "blob:x" },
    Worker: class extends Worker {
      constructor() {
        super();
        workers.push(this);
      }
    },
  });
  const [worker] = workers;
  return {
    app,
    relay,
    scripts,
    tell: (data: unknown, source: unknown = parent) => heard({ source, data }),
    says: (data: unknown) => worker?.onmessage?.({ data }),
    fails: () => worker?.onerror?.(),
  };
}

/** The files of the build that hold `words`, each named without its hash. */
const holding = (words: string) =>
  [...page]
    .filter(([, bytes]) => text(bytes).includes(words))
    .map(([name]) => name.replace(/-[\w-]{8}\./, "."));

describe("what draws charts, in a build", () => {
  it("is one script by its name's end, which the kill check reads, whole and named by what it holds", async () => {
    const [name = "", ...more] = [...page.keys()].filter((file) =>
      file.includes("charts-library-"),
    );
    const library = page.get(name);
    const hash = hashOf(library);
    expect([name, more]).toEqual([`assets/charts-library-${hash}.js`, []]);
    expect(/\bimport\s*[({"'`]|\bimportScripts\b/.test(text(library))).toBe(false);
    expect(await pageFailures(page)).toEqual([]);
    // The same script under a text's name is refused, not passed over.
    const hidden = new Map([["a.txt", bytesOf(library)]]);
    expect(await pageFailures(hidden)).toContain("a.txt: a kind of file the check doesn't know");
  });

  it("starts a worker in one place, of a script's text, and none of it is in the page's own script", () => {
    const [frame, ...others] = holding("new Worker(");
    expect([frame, others]).toEqual([expect.stringMatching(/^assets\/.*\.js$/), []]);
    expect(holding("sequenceDiagram")).toEqual(["assets/charts-library.js"]);
    const own = [...page].find(([name]) => /^assets\/index-.*\.js$/.test(name))?.[1];
    expect([text(own).includes("later"), text(own).includes("Worker")]).toEqual([true, false]);
  });

  it("ships the licence of each package in it, and the notices they hold", () => {
    const licences = text(page.get(LICENCES));
    expect(licences.match(/^@mermaid-js\/diagram-[a-z0-9]+ 13\.0\.0 \(MIT\)$/gm)?.length).toBe(34);
    expect(licences).toMatch(/^mermaid 13\.0\.0 \(MIT\)$/m);
    expect(licences).toContain("Copyright 2015, Mike Bostock");
  });
});

describe("the closed frame's page", () => {
  let html = "";
  beforeAll(async () => {
    html = await framePage();
  }, 60_000);

  it("passes on what its app and its worker say, and hears nobody else", () => {
    const frame = framed(html);
    frame.tell("from a frame beside it", {});
    frame.tell("from the app");
    frame.says("an answer");
    expect([frame.relay, frame.app]).toEqual([["from the app"], ["an answer"]]);
  });

  it("says that it is broken where its worker can't run", () => {
    const frame = framed(html);
    frame.fails();
    expect(frame.app).toEqual(["broken"]);
  });

  it("holds nothing the kill check stops, nor does the script of its worker", async () => {
    const { scripts } = framed(html);
    expect(scripts).toEqual([expect.stringContaining("new Worker(")]);
    const files = [html, ...scripts].map((held) => new TextEncoder().encode(held));
    const names = ["index.html", "assets/relay.js"];
    expect(await pageFailures(new Map(names.map((name, i) => [name, bytesOf(files[i])])))).toEqual(
      [],
    );
  });
});

it("the dev server serves the library whole, at the address the page is given", async () => {
  const server = await createServer({
    configFile: false,
    root: scratch,
    cacheDir: join(scratch, "cache"),
    logLevel: "silent",
    server: { host: "127.0.0.1", port: 0, ws: false },
    plugins: [chartDrawer()],
  });
  try {
    await server.listen();
    const given = await server.transformRequest("virtual:bazhen/chart-drawer");
    const address = addressIn(given?.code);
    const answer = await fetch(new URL(address, server.resolvedUrls?.local[0]));
    expect([answer.status, answer.headers.get("content-type")]).toEqual([200, "text/javascript"]);
    expect((await answer.text()).includes("sequenceDiagram")).toBe(true);
  } finally {
    await server.close();
  }
}, 60_000);
