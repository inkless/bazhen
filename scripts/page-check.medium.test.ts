// The kill check on what the bundler makes of the word lists it lets through, and the check as a
// release runs it: on a pack, whose bytes it hands on only when they pass.
import { spawnSync } from "node:child_process";
import { existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { afterAll, beforeAll, expect, it } from "vitest";
import { pageFailures } from "./page-check.ts";
import { type PageFiles, packed, unpacked } from "./page-pack.ts";
import { packBuild } from "./vite-plugins.ts";

type Vite = typeof import("../apps/web/node_modules/vite/dist/node/index.js");

const ROOT = fileURLToPath(new URL("..", import.meta.url));
const LANGUAGES = join(ROOT, "apps/web/node_modules/@shikijs/langs/dist");
const LISTS = ["php", "shellscript", "sql"] as const;

const scratch = mkdtempSync(join(tmpdir(), "page-check-"));
afterAll(() => rmSync(scratch, { recursive: true, force: true }));

const LOADS = LISTS.map((name) => `import(${JSON.stringify(join(LANGUAGES, `${name}.mjs`))})`);

/**
 * A page of the script `main`, else of the three languages whose word lists name `kill`, packed as
 * `make web-build` packs it.
 */
async function build(main = `console.log([${LOADS.join(",")}])`): Promise<Map<string, Buffer>> {
  const { build: vite }: Vite = await import(
    new URL("../apps/web/node_modules/vite/dist/node/index.js", import.meta.url).href
  );
  const root = join(scratch, "app");
  const outDir = join(root, "dist");
  mkdirSync(root, { recursive: true });
  writeFileSync(
    join(root, "index.html"),
    '<!doctype html><script type="module" src="/main.js"></script>',
  );
  writeFileSync(join(root, "main.js"), main);
  await vite({
    configFile: false,
    root,
    logLevel: "silent",
    plugins: [packBuild()],
    build: { outDir, emptyOutDir: true },
  });
  return unpacked(readFileSync(`${outDir}.pack`));
}

let page: PageFiles = new Map();
beforeAll(async () => {
  page = await build();
}, 60_000);

/** The page with the built file of the language `list` put through `edit`. */
function edited(list: string, edit: (script: string) => string): PageFiles {
  const [name, script] = [...page].find(([file]) => file.startsWith(`assets/${list}-`)) ?? [];
  if (name === undefined || script === undefined) throw new Error(`${list} isn't in the build`);
  const next = edit(Buffer.from(script).toString("utf8"));
  return new Map([...page, [name, Buffer.from(next)]]);
}

it("lets through the word lists of three languages, in one build and in the next", async () => {
  expect(await pageFailures(page)).toEqual([]);
  expect(await pageFailures(await build())).toEqual([]);
});

it("stops at a kill typed into a shell, as the build writes it", async () => {
  const line = "kill -9 ${pid}";
  const main = [
    "const send = (line) => fetch('/v1/shell', { method: 'POST', body: line });",
    "globalThis.stop = (pid) => {",
    `send(\`${line}\`);`,
    "send(pid);",
    "};",
  ].join("\n");
  expect(await pageFailures(await build(main))).toEqual([
    expect.stringMatching(/^assets\/index-[^:]*: "a kill by .*kill -9 \$\{\w+(?:\.pid)?\}/),
  ]);
});

it.each(LISTS)("stops at the word list of %s once a word near its end is another", async (list) => {
  const changed = edited(list, (script) => {
    const last = script.lastIndexOf('"name":"');
    expect(last).toBeGreaterThan(script.length * 0.9);
    return `${script.slice(0, last)}"name":"other.${script.slice(last + 8)}`;
  });
  expect(await pageFailures(changed)).toEqual([
    expect.stringMatching(new RegExp(`^assets/${list}-[^:]*: "a kill by .*sha256 [0-9a-f]{64}`)),
  ]);
});

it.each(LISTS)("stops at a kill in the file that holds the word list of %s", async (list) => {
  const planted = edited(list, (script) => `${script};globalThis.a=()=>process.kill(4242,9);`);
  expect(await pageFailures(planted)).toEqual([
    expect.stringMatching(new RegExp(`^assets/${list}-[^:]*: it names process\\.kill$`)),
    expect.stringMatching(new RegExp(`^assets/${list}-[^:]*: "process\\.kill"`)),
  ]);
});

/** The check as a release runs it on `files`: how it ended, and what it left for the daemon. */
async function run(files: PageFiles) {
  const [from, to] = [join(scratch, "dist.pack"), join(scratch, "page.pack")];
  const pack = await packed(files);
  writeFileSync(from, pack);
  rmSync(to, { force: true });
  const { status, stderr } = spawnSync(
    process.execPath,
    [join(ROOT, "scripts/page-check.ts"), from, to],
    { encoding: "utf8" },
  );
  return { status, stderr, handed: existsSync(to) ? readFileSync(to).equals(pack) : undefined };
}

it("hands on the very bytes it checked, and none when it finds a kill", async () => {
  expect(await run(page)).toEqual({ status: 0, stderr: "", handed: true });
  const planted = edited("sql", (script) => `${script};process.kill(4242,9);`);
  const stopped = await run(planted);
  expect(stopped).toMatchObject({ status: 1, handed: undefined });
  expect(stopped.stderr).toContain("The page can't go into a release:");
});

it("stops where there is no pack to check", () => {
  const { status } = spawnSync(
    process.execPath,
    [join(ROOT, "scripts/page-check.ts"), join(scratch, "none.pack"), join(scratch, "to")],
    { encoding: "utf8" },
  );
  expect([status === 0, existsSync(join(scratch, "to"))]).toEqual([false, false]);
});
