import {
  existsSync,
  mkdirSync,
  mkdtempSync,
  readdirSync,
  readFileSync,
  rmSync,
  writeFileSync,
} from "node:fs";
import { tmpdir } from "node:os";
import { join, posix, relative } from "node:path";
import { fileURLToPath } from "node:url";
import { afterAll, beforeAll, describe, expect, it } from "vitest";
import webConfig from "../apps/web/vite.config.ts";
import { unpacked } from "./page-pack.ts";
import { SHIPPED_NOTICE, SYMBOLS_FILE, TEXT_FACES, textFile } from "./terminal-font.ts";
import { fontFolders, licenceOut, pinOf } from "./tokens.ts";
import { BUILD_ID, LICENCES, buildIdentity, packBuild, packageOf } from "./vite-plugins.ts";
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
  /** The licences it ships. */
  readonly licences: string;
  /** What its page and its file say it is. */
  readonly names: readonly [page: string | undefined, file: string];
}

/** What the page and the file of the build in `outDir` say it is. */
const namesIn = (outDir: string): Built["names"] => [
  /<meta name="bazhen-build" content="([^"]*)"/.exec(
    readFileSync(join(outDir, "index.html"), "utf8"),
  )?.[1],
  readFileSync(join(outDir, BUILD_ID), "utf8").trim(),
];

/** An app's production build, from its own config, as `make web-build` makes apps/web's. */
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
    licences: readFileSync(join(outDir, LICENCES), "utf8"),
    names: namesIn(outDir),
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

type App = "web";
const APPS: Record<App, Config> = {
  web: webConfig({ mode: "production", command: "build" }),
};
const APP_NAMES: readonly App[] = ["web"];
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
    const shipped = expect.arrayContaining([
      "apple-touch-icon.png",
      "icon.svg",
      "manifest.webmanifest",
    ]);
    expect(files).toEqual(shipped);
    // Control: a build without the icon doesn't hold them all.
    expect(files.filter((f) => f !== "icon.svg")).not.toEqual(shipped);
  });
});

it("apps/web's page links its icon from the root", () => {
  expect(built("web").urls).toEqual(expect.arrayContaining(["/icon.svg", "/apple-touch-icon.png"]));
});

it("apps/web's build names itself the same in its page as in the file the daemon reads", () => {
  const [page, file] = built("web").names;
  expect(page).toMatch(/^[0-9a-f]{64}$/);
  expect(file).toBe(page);
});

/** What the pack beside the build in `outDir` holds. */
const packedIn = (outDir: string) => unpacked(readFileSync(`${outDir}.pack`));

/** Each file of the build in `outDir`, by its path from there. */
const filesIn = (outDir: string) =>
  new Map(
    readdirSync(outDir, { recursive: true, withFileTypes: true })
      .filter((entry) => entry.isFile())
      .map((entry) => join(entry.parentPath, entry.name))
      .toSorted()
      .map((file) => [relative(outDir, file), readFileSync(file)] as const),
  );

it("apps/web's build is packed beside it, each file of it and no other, as it is", () => {
  const outDir = join(scratch, "web");
  const files = filesIn(outDir);
  expect([...files.keys()]).toEqual(expect.arrayContaining(["index.html", "icon.svg", BUILD_ID]));
  const packed = packedIn(outDir);
  expect([...packed.keys()].toSorted()).toEqual([...files.keys()].toSorted());
  expect([...files].filter(([name, held]) => !packed.get(name)?.equals(held))).toEqual([]);
});

it("packs a build again as what it now holds, with nothing of the one before", async () => {
  await nameOf({ "index.html": "<!doctype html><title>one</title>" });
  const outDir = join(scratch, "small", "dist");
  const before = [...packedIn(outDir).keys()];
  await nameOf({
    "index.html": '<!doctype html><script type="module" src="/main.js"></script>',
    "main.js": "console.log(2)",
  });
  const after = [...packedIn(outDir).keys()];
  expect([before.length, after.length]).toEqual([2, 3]);
  expect(after).toEqual([...filesIn(outDir).keys()]);
});

it("leaves no pack of the build before beside a build that fails", async () => {
  await nameOf({ "index.html": "<!doctype html><title>one</title>" });
  const pack = join(scratch, "small", "dist.pack");
  expect(existsSync(pack)).toBe(true);
  await expect(
    nameOf({
      "index.html": '<!doctype html><script type="module" src="/main.js"></script>',
      "main.js": 'import "./gone.js"',
    }),
  ).rejects.toThrow("gone.js");
  expect(existsSync(pack)).toBe(false);
});

/** What a small app of `files` is named, built where the one before was, as a checkout's is. */
async function nameOf(files: Readonly<Record<string, string>>): Promise<string> {
  const vite: unknown = await import(
    new URL("../apps/web/node_modules/vite/dist/node/index.js", import.meta.url).href
  );
  if (!isVite(vite)) throw new Error("apps/web's vite isn't Vite's Node API");
  const root = join(scratch, "small");
  mkdirSync(root, { recursive: true });
  for (const [name, text] of Object.entries(files)) writeFileSync(join(root, name), text);
  const outDir = join(root, "dist");
  await vite.build({
    configFile: false,
    root,
    logLevel: "silent",
    plugins: [buildIdentity(), packBuild()],
    build: { outDir, emptyOutDir: true },
  });
  return namesIn(outDir)[1];
}

it("names a build by what it holds: another script or style is another build", async () => {
  const small = {
    "index.html":
      '<!doctype html><html><head><link rel="stylesheet" href="/a.css"></head>' +
      '<body><script type="module" src="/main.js"></script></body></html>',
    "a.css": "body { color: red }",
    "main.js": 'import("./later.js").then(({ say }) => say());',
    "later.js": 'export const say = () => console.log("one");',
  };
  const names = [
    await nameOf(small),
    await nameOf(small),
    await nameOf({ ...small, "a.css": "body { color: blue }" }),
    await nameOf({ ...small, "later.js": 'export const say = () => console.log("two");' }),
  ];
  expect(names.map((name) => names.indexOf(name))).toEqual([0, 0, 2, 3]);
});

/** The scripts of the build named `name`, before its hash. */
const named = (name: string) =>
  built("web").files.filter((file) => file.startsWith(`assets/${name}-`) && file.endsWith(".js"));

describe("apps/web's build, for what an agent changed", () => {
  it("keeps what draws the lines out of the page's own script", () => {
    const { urls } = built("web");
    expect([named("ChangesCode").length, urls.filter((url) => url.includes("Changes"))]).toEqual([
      1,
      [],
    ]);
  });

  it("ships the languages the app lists, and no other, nor a theme or wasm of the library's", () => {
    const has = ["rust", "typescript", "abap", "wolfram", "github-dark", "pierre-dark", "wasm"];
    expect(has.map((name) => [name, named(name).length])).toEqual([
      ["rust", 1],
      ["typescript", 1],
      ["abap", 0],
      ["wolfram", 0],
      ["github-dark", 0],
      ["pierre-dark", 0],
      ["wasm", 0],
    ]);
  });

  it("ships the licences of the packages it bundles", () => {
    const { licences } = built("web");
    expect(licences).toMatch(/^@pierre\/diffs \S+ \(apache-2\.0\)\n\n\s*Apache License\n/m);
    expect(licences).toMatch(/^@shikijs\/langs \S+ \(MIT\)\n\nMIT License\n/m);
    expect(licences).toMatch(/^react \S+ \(MIT\)\n\nMIT License\n/m);
  });

  it("ships the licences of the grammars it colours code by, and none without a licence", () => {
    const { licences } = built("web");
    expect(licences).toMatch(/^Files: .*\brust\.json\b/m);
    expect(licences).toMatch(
      /^The grammar terraform, whose source is at https:\S+\n\nFiles: .*\n.*\nSPDX: +MPL-2\.0\n/m,
    );
    expect(licences).toMatch(/^The grammar toml, from https:\S+\n\n# Installation\n/m);
    expect(licences).toMatch(/^The grammar yaml, from https:\S+\n\nThe MIT License \(MIT\)\n/m);
    expect(licences).not.toMatch(/glsl/i);
  });

  it("ships the licences of the icons and colours it has from others", () => {
    const { licences } = built("web");
    expect(licences).toMatch(/^The icons \(design\/icons\)\n\nISC License\n/m);
    expect(licences).toMatch(/^The colours of solarized \S+\n\nCopyright \(c\) 2011 Ethan/m);
    expect(licences).toMatch(/^The colours of gruvbox \S+\n\nGruvbox, by Pavel Pertsev/m);
  });
});

it.each([
  [
    "/r/node_modules/.pnpm/react@19/node_modules/react/index.js",
    "/r/node_modules/.pnpm/react@19/node_modules/react",
  ],
  ["\0/r/node_modules/@a/b/c.js?x", "/r/node_modules/@a/b"],
  ["/r/apps/web/src/app.tsx", null],
])("finds the package %s is of", (module, folder) => {
  expect(packageOf(module)).toBe(folder);
});
