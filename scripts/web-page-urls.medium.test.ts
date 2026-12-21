import { mkdtempSync, readFileSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { afterAll, expect, it } from "vitest";
import appConfig from "../apps/poc/vite.config.ts";

type Vite = typeof import("../apps/poc/node_modules/vite/dist/node/index.js");

const web = fileURLToPath(new URL("../apps/poc/", import.meta.url));
const vite = new URL("../apps/poc/node_modules/vite/dist/node/index.js", import.meta.url).href;
const scratch = mkdtempSync(join(tmpdir(), "bz-web-build-"));

afterAll(() => rmSync(scratch, { recursive: true, force: true }));

const isVite = (module: unknown): module is Vite =>
  typeof module === "object" && module !== null && "build" in module;

/**
 * Every src and href of the index.html the daemon serves, built from apps/poc's config as
 * `make web-build` does. When the daemon serves apps/web's bundle instead, this builds that app.
 */
async function builtPageUrls(): Promise<string[]> {
  const loaded: unknown = await import(vite);
  if (!isVite(loaded)) throw new Error(`${vite} isn't Vite's Node API`);
  const config = appConfig({ command: "build", mode: "production" });
  await loaded.build({
    ...config,
    configFile: false,
    root: web,
    mode: "production",
    logLevel: "silent",
    build: { ...config.build, outDir: scratch, emptyOutDir: true },
  });
  const page = readFileSync(join(scratch, "index.html"), "utf8");
  return [...page.matchAll(/\s(?:src|href)="([^"]*)"/g)].flatMap(([, url]) => url ?? []);
}

const fromRoot = /^\/(?!\/)/;

// The daemon serves this page at any depth (`/notebook/notes/plan.md`), where a relative URL
// would name a file under that path, and get the page again in place of a script.
it("the built page names each URL from the root, so it loads at any path", async () => {
  const urls = await builtPageUrls();
  expect(urls.filter((url) => !fromRoot.test(url))).toEqual([]);
  expect([
    urls.some((url) => /^\/assets\/[^/]+\.js$/.test(url)),
    urls.some((url) => /^\/assets\/[^/]+\.css$/.test(url)),
  ]).toEqual([true, true]);
}, 60_000);
