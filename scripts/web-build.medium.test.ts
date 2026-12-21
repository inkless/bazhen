import { mkdtempSync, readdirSync, readFileSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, posix, relative } from "node:path";
import { fileURLToPath } from "node:url";
import { afterAll, beforeAll, describe, expect, it } from "vitest";
import pocConfig from "../apps/poc/vite.config.ts";
import webConfig from "../apps/web/vite.config.ts";
import { SHIPPED_NOTICE, SYMBOLS_FILE, TEXT_FACES, textFile } from "./terminal-font.ts";
import { fontFolders, licenceOut, pinOf } from "./tokens.ts";
import { WEB_PUBLIC, webPublicDir } from "./web-public.ts";

type Vite = typeof import("../apps/web/node_modules/vite/dist/node/index.js");
type Config = import("../apps/web/node_modules/vite/dist/node/index.js").UserConfig;

const ROOT = fileURLToPath(new URL("..", import.meta.url));
const scratch = mkdtempSync(join(tmpdir(), "bz-web-build-"));

afterAll(() => rmSync(scratch, { recursive: true, force: true }));

const isVite = (module: unknown): module is Vite =>
  typeof module === "object" && module !== null && "build" in module;

interface Built {
  /** Every src and href of its index.html. */
  readonly urls: string[];
  /** Every file of the build, by its path from the build's root. */
  readonly files: string[];
}

/** An app's production build, from its own config, as `make web-build` and `web-app-build` do. */
async function build(app: string, config: Config): Promise<Built> {
  const vite = new URL(`../apps/${app}/node_modules/vite/dist/node/index.js`, import.meta.url);
  const loaded: unknown = await import(vite.href);
  if (!isVite(loaded)) throw new Error(`${vite.href} isn't Vite's Node API`);
  const outDir = join(scratch, app);
  await loaded.build({
    ...config,
    configFile: false,
    root: join(ROOT, "apps", app),
    mode: "production",
    logLevel: "silent",
    build: { ...config.build, outDir, emptyOutDir: true },
  });
  const page = readFileSync(join(outDir, "index.html"), "utf8");
  return {
    urls: [...page.matchAll(/\s(?:src|href)="([^"]*)"/g)].flatMap(([, url]) => url ?? []),
    files: readdirSync(outDir, { recursive: true, encoding: "utf8" }).map((f) =>
      f.split("\\").join("/"),
    ),
  };
}

/** Each bundled face's file name, with the path of the notice the page ships for it. */
const notices = new Map<string, string>([
  ...fontFolders(ROOT).flatMap((folder) => {
    const pin = pinOf(folder);
    const notice = posix.relative(WEB_PUBLIC, licenceOut(pin.family));
    return pin.faces.map((face) => [face.file, notice] as const);
  }),
  ...[...TEXT_FACES.map(textFile), SYMBOLS_FILE].map(
    (file) => [file, relative(webPublicDir, SHIPPED_NOTICE)] as const,
  ),
]);

/** A built asset's source file name: Vite adds `-` and an 8-character hash. */
const sourceOf = (asset: string) => asset.replace(/^assets\/(.*)-[\w-]{8}(\.woff2)$/, "$1$2");

/** The fonts among `files` whose licence notice isn't among them. */
const unlicensed = (files: readonly string[]) =>
  files
    .filter((f) => f.endsWith(".woff2"))
    .filter((f) => {
      const notice = notices.get(sourceOf(f));
      return notice === undefined || !files.includes(notice);
    });

const fromRoot = /^\/(?!\/)/;

type App = "poc" | "web";
const APPS: Record<App, Config> = {
  poc: pocConfig,
  web: webConfig({ mode: "production", command: "build" }),
};
const APP_NAMES: readonly App[] = ["poc", "web"];
const builds = new Map<string, Built>();

beforeAll(async () => {
  for (const app of APP_NAMES) builds.set(app, await build(app, APPS[app]));
}, 120_000);

/** An app's build, which `beforeAll` made. */
function built(app: App): Built {
  const out = builds.get(app);
  if (out === undefined) throw new Error(`apps/${app} wasn't built`);
  return out;
}

describe.each(APP_NAMES)("apps/%s's build", (app) => {
  // The daemon serves this page at any depth (`/notebook/notes/plan.md`), where a relative URL
  // would name a file under that path, and get the page again in place of a script.
  it("names each URL of the page from the root, so it loads at any path", () => {
    const { urls } = built(app);
    expect(urls.filter((url) => !fromRoot.test(url))).toEqual([]);
    expect([
      urls.some((url) => /^\/assets\/[^/]+\.js$/.test(url)),
      urls.some((url) => /^\/assets\/[^/]+\.css$/.test(url)),
    ]).toEqual([true, true]);
  });

  // The OFL lets a font ship only with its licence.
  it("ships each font it serves with that font's licence notice", () => {
    const { files } = built(app);
    const fonts = files.filter((f) => f.endsWith(".woff2"));
    expect(fonts.map(sourceOf).toSorted()).toEqual([...notices.keys()].toSorted());
    expect(unlicensed(files)).toEqual([]);
    // Control: a build without the mono faces' notice leaves them unlicensed.
    const mono = relative(webPublicDir, SHIPPED_NOTICE);
    expect(unlicensed(files.filter((f) => f !== mono))).toHaveLength(TEXT_FACES.length + 1);
  });

  it("ships the app icon and the web manifest", () => {
    const { files } = built(app);
    const shipped = expect.arrayContaining(["icon.svg", "manifest.webmanifest"]);
    expect(files).toEqual(shipped);
    // Control: a build without the icon doesn't hold both.
    expect(files.filter((f) => f !== "icon.svg")).not.toEqual(shipped);
  });
});

it("apps/web's page links its icon from the root", () => {
  expect(built("web").urls).toContain("/icon.svg");
});
