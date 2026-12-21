import { execFileSync } from "node:child_process";
import { mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { afterAll, describe, expect, it } from "vitest";

const repo = fileURLToPath(new URL("..", import.meta.url));
const PLUGIN = fileURLToPath(new URL("./lint-plugin.ts", import.meta.url));
const dir = mkdtempSync(join(tmpdir(), "bz-lint-plugin-"));
afterAll(() => rmSync(dir, { recursive: true, force: true }));

/** What oxlint reports under a `bazhen(<rule>)` in `source`, by line and rule, as it reports them. */
function reports(source: string): { line: number; rule: string }[] {
  const file = join(dir, "fixture.ts");
  writeFileSync(file, source);
  let out = "";
  try {
    execFileSync(
      join(repo, "node_modules/.bin/oxlint"),
      ["-c", join(repo, ".oxlintrc.json"), "-f", "unix", file],
      {
        cwd: repo,
        encoding: "utf8",
      },
    );
  } catch (error) {
    out = String(Reflect.get(Object(error), "stdout"));
  }
  return [...out.matchAll(/fixture\.ts:(\d+):\d+: .* \[\w+\/bazhen\(([\w-]+)\)\]/g)].map((m) => ({
    line: Number(m[1]),
    rule: m[2] ?? "",
  }));
}

/** The lines oxlint reports under `bazhen(signal-guard)` in `source`. */
const flagged = (source: string) =>
  reports(source)
    .filter((r) => r.rule === "signal-guard")
    .map((r) => r.line)
    .toSorted((a, b) => a - b);

const FIXTURE = [
  'import { execFileSync, execSync, spawn } from "node:child_process";',
  'import { spawn as launch, execFile } from "node:child_process";',
  'import * as cp from "node:child_process";',
  'import { kill } from "node:process";',
  'import { promisify } from "node:util";',
  "declare const pty: { spawn(argv: string[]): void };",
  "declare const z: { literal(v: string): unknown };",
  "declare const describe: (name: string) => void;",
  "const run = promisify(execFile);",
  'const bin = "tmux";',
  'const argv = ["/usr/bin/tmux", "kill-server"];',
  'execFileSync("tmux", ["-L", "default", "kill-server"]);',
  'pty.spawn(["tmux", "attach-session"]);',
  'void run("tmux", ["list-sessions"]);',
  "execSync(`tmux kill-server`);",
  'spawn("tmux -L default kill-server");',
  'process.kill(-1, "SIGKILL");',
  'process["kill"](1, "SIGTERM");',
  'launch("tmux", []);',
  'execFileSync("/usr/bin/tmux", ["kill-server"]);',
  'execFileSync("sh", ["-c", "tmux kill-server"]);',
  'execFileSync("env", ["tmux", "kill-server"]);',
  'execFileSync(bin, ["kill-server"]);',
  'spawn(argv[0] ?? "", []); execFileSync("x", argv);',
  'execFileSync.call(null, "tmux", ["kill-server"]);',
  'cp.execFileSync("tmux", ["kill-server"]);',
  'globalThis.process.kill(1, "SIGTERM");',
  "const { kill: stop } = process;",
  'execFileSync("git", ["status"]);',
  'execFileSync("tmuxinator", []);',
  'z.literal("tmux");',
  'describe("tmux runtime on a private server");',
  "void new Error(`tmux ${bin} failed`);",
  "void [kill, stop];",
  "declare const linuxNotifier: (binary: string) => void;",
  'linuxNotifier("/usr/bin/tmux");',
  'linuxNotifier("/usr/bin/notify-send");',
  "declare const spawnGroup: (command: string, args: string[]) => void;",
  'spawnGroup("tmux", ["kill-server"]);',
  'import proc from "node:process";',
  'import * as nproc from "node:process";',
  'proc.kill(-1, "SIGKILL");',
  'nproc.kill(1, "SIGTERM");',
  "process.abort();",
  'proc["abort"]();',
  "const { abort } = process;",
  'import { abort as die } from "node:process";',
  "const controller = new AbortController(); controller.abort(); void [abort, die];",
  "process._kill(1, 9);",
  'export { kill as end } from "node:process";',
  'export { readFileSync } from "node:fs";',
].join("\n");

describe("the signal-guard lint rule", () => {
  it("flags every signal, and no process start, tmux's or another's", () => {
    expect(reports(FIXTURE).toSorted((a, b) => a.line - b.line)).toEqual(
      [4, 17, 18, 27, 28, 42, 43, 44, 45, 46, 47, 49, 50].map((line) => ({
        line,
        rule: "signal-guard",
      })),
    );
  });
});

describe("the signal-guard rule on process passed on whole", () => {
  it("flags process re-exported or exported under a name of this file's, and an alias by default", () => {
    expect(
      flagged(
        [
          'export * from "node:process";',
          'export * as nsp from "process";',
          'export { default } from "node:process";',
          'export { pid, default as dp } from "process";',
          'import { default as p1 } from "node:process";',
          'import p2, { pid as id } from "process";',
          "p1.abort();",
          "p2._kill(1, 9);",
          "export const p3 = process;",
          "export let p4 = globalThis.process;",
          "export { p1 };",
          "export { p2 as p6, other };",
          "export default p1;",
          "const other = 1;",
          'export * from "./mine.ts";',
          'export type * from "node:process";',
          'export { pid as pd } from "node:process";',
          "export const p7 = process.pid;",
          "export { other as o };",
          "void id;",
        ].join("\n"),
      ),
    ).toEqual([1, 2, 3, 4, 7, 8, 9, 10, 11, 12, 13]);
    expect(flagged("export = process;")).toEqual([1]);
    expect(flagged("export default globalThis.process;")).toEqual([1]);
  });
});

/** The lines oxlint reports under `bazhen(<rule>)` in `source`, the rule on as in product. */
function reportedBy(rule: string, source: string, options?: object): number[] {
  const config = join(dir, `${rule}.json`);
  writeFileSync(
    config,
    JSON.stringify({
      jsPlugins: [PLUGIN],
      rules: { [`bazhen/${rule}`]: options === undefined ? "error" : ["error", options] },
    }),
  );
  const file = join(dir, "stdio.ts");
  writeFileSync(file, source);
  let out = "";
  try {
    execFileSync(join(repo, "node_modules/.bin/oxlint"), ["-c", config, "-f", "unix", file], {
      cwd: repo,
      encoding: "utf8",
    });
  } catch (error) {
    out = String(Reflect.get(Object(error), "stdout"));
  }
  return [...out.matchAll(/stdio\.ts:(\d+):\d+: .* \[\w+\/bazhen\(([\w-]+)\)\]/g)]
    .filter((m) => m[2] === rule)
    .map((m) => Number(m[1]))
    .toSorted((a, b) => a - b);
}

/** The 1-based lines of `source` from `first` to `first + count - 1`. */
const lines = (first: number, count: number) => Array.from({ length: count }, (_, i) => first + i);

const IMPORTS = [
  'import { execFile, execFileSync, spawn } from "node:child_process";',
  'import * as cp from "node:child_process";',
  'import cpd, { fork } from "child_process";',
  'import { default as cpx } from "node:child_process";',
  'import type * as cpt from "node:child_process";',
  'import type { spawn as typedSpawn } from "node:child_process";',
  'import { type spawn as inlineTyped } from "node:child_process";',
  'import { promisify } from "node:util";',
  'import util from "node:util";',
  'import { createRequire } from "node:module";',
  'import type { ChildProcess } from "node:child_process";',
  "declare const require: (id: string) => unknown;",
  "declare const module: { require(id: string): unknown };",
];

/** Each a start, or child_process, reached other than by a call the rule reads. */
const UNFOLLOWED = [
  "export const seams = { spawn };",
  "export const exportedRun = promisify(execFile);",
  "export const exportedAlias = spawn;",
  "const alias = execFileSync; export const passed = [alias];",
  "export const whole = cp;",
  "export const uncalled = cp.spawn;",
  "export const { execSync } = cp;",
  "export const defaulted = [cpd];",
  "export const renamedDefault = [cpx];",
  "export const nested = cpd.default;",
  "import qualified = cp.execFile;",
  "export { fork };",
  'Reflect.apply(execFile, null, ["git", []]);',
  'void promisify(execFile)("git", []);',
  'export const computed = cp["execFile"];',
  'export const dynamic = (name: "spawn") => cp[name];',
  'require("child_process");',
  'module.require("node:child_process");',
  'createRequire(import.meta.url)("node:child_process");',
  'const req = createRequire(import.meta.url); req("node:child_process");',
  'const r = require; r("child_process");',
  'const r2 = req; r2("child_process");',
  'process.getBuiltinModule("node:child_process");',
  'void import("node:child_process");',
  'const cpName = "node:child_process"; void import(cpName);',
  'export { spawn as launch } from "child_process";',
  'export * from "node:child_process";',
  'import cpr = require("node:child_process");',
];

/** Each a start called where the rule reads it, or a mention that starts nothing. */
const FOLLOWED = [
  'execFile("git", []);',
  'spawn<string>("git", []);',
  'cp?.spawn("git", []);',
  'execFileSync.call(null, "git", []);',
  'cp.execFile.apply(null, ["git", []]);',
  'const runner = promisify(execFile); void runner("git", []);',
  'const ef = execFile; ef("git", []);',
  'void cpd.spawn("git"); void fork("x"); void cpr;',
  'export const named = ["child_process", "node:child_process"].includes("node:child_process");',
  'require("node:fs"); void import("node:fs");',
  'export type { ChildProcess as Child } from "node:child_process";',
  'export { type spawn as InlineSpawnType } from "node:child_process";',
  'export type { spawn as SpawnType } from "node:child_process";',
  'export type * from "node:child_process";',
  'import type cpTyped = require("node:child_process");',
  'export const isStart = typeof spawn === "function" && typeof cp === "object";',
  'const viaUtil = util.promisify(execFile); void viaUtil("git", []);',
  "export const spreadMember = (argv: [string]) => cp.execFile(...argv);",
  "type Start = typeof spawn; type Options = cp.SpawnOptions; type Module = typeof cp;",
  "const keyed = { spawn: 1 }; void keyed.spawn;",
  "export function shadow(spawn: () => void) { return spawn; }",
  "export const child: ChildProcess | null = null;",
  "export type Spawned = ReturnType<typeof cpt.spawn>;",
  "export type { typedSpawn, inlineTyped };",
  "export type Typed = typeof cpTyped;",
  "declare const statement: { run(...values: unknown[]): void }; statement.run(...[1, 2]);",
];

describe("the start-guard rule", () => {
  it("flags every start or module reached other than by a call it reads, and nothing it can follow", () => {
    const first = IMPORTS.length + 1;
    const source = [...IMPORTS, ...UNFOLLOWED, ...FOLLOWED].join("\n");
    expect([...new Set(reportedBy("start-guard", source))]).toEqual(
      lines(first, UNFOLLOWED.length),
    );
  });
});

const WIDGETS = {
  modules: ["react-aria-components", "react-aria-components/*", "react-stately", "react-stately/*"],
};

/** Each a listed module loaded by an import the import matrix can't read. */
const LOADED_AROUND_THE_MATRIX = [
  'void import("react-aria-components").then((m) => m.UNSTABLE_Toast);',
  "void import(`react-stately`);",
  'void import("react-aria-components/dist/main");',
  'export type Props = import("react-aria-components").ButtonProps;',
  'export type Stately = typeof import("react-stately");',
];

/** Each a static import, a module not listed, or a name made at run time. */
const LEFT_TO_THE_MATRIX = [
  'import { Button } from "react-aria-components";',
  'import type { ToastQueue } from "react-stately";',
  'export { Dialog } from "react-aria-components";',
  'void import("react-aria-components-extra");',
  'void import("./Button.tsx");',
  'export type Local = typeof import("./tokens.json");',
  "export const chosen = (name: string) => import(name);",
  "void Button;",
];

describe("the static-import rule", () => {
  it("flags a listed module loaded by import() or a type import, and no static import or other module", () => {
    const source = [...LOADED_AROUND_THE_MATRIX, ...LEFT_TO_THE_MATRIX].join("\n");
    expect([...new Set(reportedBy("static-import", source, WIDGETS))]).toEqual(
      lines(1, LOADED_AROUND_THE_MATRIX.length),
    );
  });
});

const asyncStarts = (source: string) => reportedBy("stdio-guard", source);

describe("the stdio-guard rule", () => {
  it("flags each async start, by whatever name it is bound, and no sync one", () => {
    expect(
      asyncStarts(
        [
          'import { execFile, spawn as sp, fork, execFileSync, type ChildProcess } from "node:child_process";',
          'import * as cp from "child_process";',
          'import cpd from "node:child_process";',
          'import { promisify } from "node:util";',
          "const run = promisify(execFile);",
          "const ef = cp.execFile;",
          'execFile("ps", [], () => {});',
          'sp("ps", []);',
          'fork("x.js");',
          'void run("ps", []);',
          'ef("ps", [], () => {});',
          'cp.spawn("ps", []);',
          'cpd.exec("ps", () => {});',
          'execFileSync("ps", []);',
          'cp.spawnSync("ps", []);',
          "declare const other: (c: ChildProcess) => void;",
          "void other;",
        ].join("\n"),
      ),
    ).toEqual([5, 6, 7, 8, 9, 12, 13]);
  });

  it("flags every other reach of one, a ChildProcess made by hand, child_process loaded at run time, and a start host-guard's heard() let through", () => {
    expect(
      asyncStarts(
        [
          'import { spawn, execFile, ChildProcess } from "node:child_process";',
          'import * as cp from "node:child_process";',
          'import { promisify } from "node:util";',
          "declare const flag: boolean;",
          'spawn.call(null, "ps", []);',
          "const o = { start: spawn };",
          'void promisify(execFile)("ps", []);',
          "const pick = flag ? spawn : null;",
          "const { spawn: s2 } = cp;",
          'const r = require("node:child_process");',
          'void import("child_process");',
          "export { execFile };",
          'cp["spawn"]("ps", []);',
          'const k = "spawn";',
          'cp[k]("ps", []);',
          "const t = require(`node:child_process`);",
          "new ChildProcess();",
          "new cp.ChildProcess();",
          "declare const kept: ChildProcess;",
          "void [o, pick, s2, r, t, kept];",
          "function f(spawn: () => void) { spawn(); }",
          "void f;",
          'import * as hg from "@bazhen/host-guard";',
          'hg.heard(cp.spawn("ps", []));',
        ].join("\n"),
      ),
    ).toEqual([5, 6, 7, 8, 9, 10, 11, 12, 13, 15, 16, 17, 18, 24]);
  });
});

/** The lines of `source`, a .tsx, that the rule reports, by a config that turns it on alone. */
function drawn(source: string): number[] {
  const file = join(dir, "icon-fixture.tsx");
  const config = join(dir, "icon-only.json");
  writeFileSync(file, source);
  writeFileSync(
    config,
    JSON.stringify({
      jsPlugins: [PLUGIN],
      rules: { "bazhen/icon-only": "error" },
    }),
  );
  let out = "";
  try {
    execFileSync(join(repo, "node_modules/.bin/oxlint"), ["-c", config, "-f", "unix", file], {
      cwd: repo,
      encoding: "utf8",
    });
  } catch (error) {
    out = String(Reflect.get(Object(error), "stdout"));
  }
  return [...out.matchAll(/icon-fixture\.tsx:(\d+):\d+: .*bazhen\(icon-only\)/g)].map((m) =>
    Number(m[1]),
  );
}

describe("icon-only", () => {
  it("flags a JSX svg wherever it sits, and no other element", () => {
    expect(
      drawn(
        [
          'const a = <svg viewBox="0 0 24 24" />;',
          'const b = <div><svg><path d="M0 0" /></svg></div>;',
          "const c = () => <p>text <svg /></p>;",
          'const d = <Icon name="check" />;',
          'const e = <path d="M0 0" />;',
          "void [a, b, c, d, e];",
        ].join("\n"),
      ),
    ).toEqual([1, 2, 3]);
  });

  it("flags createElement of the string svg, bare or as a member, and no other element", () => {
    expect(
      drawn(
        [
          "declare const React: { createElement(tag: unknown, props?: unknown): unknown };",
          "declare const createElement: (tag: unknown, props?: unknown) => unknown;",
          "declare const Icon: () => null;",
          "declare const tag: string;",
          'void createElement("svg");',
          'void React.createElement("svg", null);',
          'void createElement("div");',
          'void createElement(Icon, { name: "check" });',
          "void createElement(tag);",
          'void React.createElement("svg");',
        ].join("\n"),
      ),
    ).toEqual([5, 6, 10]);
  });

  it("flags dangerouslySetInnerHTML as a JSX attribute or an object key, and no other prop", () => {
    expect(
      drawn(
        [
          'const a = <div dangerouslySetInnerHTML={{ __html: "<svg/>" }} />;',
          'const b = { dangerouslySetInnerHTML: { __html: "x" } };',
          'const c = { "dangerouslySetInnerHTML": 1 };',
          'const d = <div title="x" className="y" />;',
          "const e = { innerText: 1 };",
          "void [a, b, c, d, e];",
        ].join("\n"),
      ),
    ).toEqual([1, 2, 3]);
  });

  it("flags createElementNS of svg, and no other namespace element", () => {
    expect(
      drawn(
        [
          "declare const document: { createElementNS(ns: string, tag: string): unknown };",
          'const ns = "http://www.w3.org/2000/svg";',
          'void document.createElementNS(ns, "svg");',
          'void document.createElementNS(ns, "path");',
          'void document.createElementNS("svg", "g");',
        ].join("\n"),
      ),
    ).toEqual([3]);
  });

  it("flags an assignment to innerHTML or outerHTML and any insertAdjacentHTML, and no read or other write", () => {
    expect(
      drawn(
        [
          "declare const el: { innerHTML: string; outerHTML: string; textContent: string };",
          "declare const adjacent: { insertAdjacentHTML(where: string, html: string): void };",
          'el.innerHTML = "<svg/>";',
          'el["outerHTML"] = "x";',
          'adjacent.insertAdjacentHTML("beforeend", "x");',
          'el.textContent = "x";',
          "void el.innerHTML;",
        ].join("\n"),
      ),
    ).toEqual([3, 4, 5]);
  });
});

describe("size-query", () => {
  it("flags a matchMedia of the viewport's size or shape, or of a query it can't read, and no other", () => {
    const asked = [
      'matchMedia("(max-width: 700px)");',
      'window.matchMedia("(width < 700px)");',
      'matchMedia("(min-height: 500px)");',
      'matchMedia("screen and (orientation: portrait)");',
      'matchMedia("(min-aspect-ratio: 16/9)");',
      "matchMedia(`(max-device-width: 40rem)`);",
      "declare const query: string;",
      "matchMedia(query);",
      "matchMedia(`(max-width: ${700}px)`);",
    ];
    const kept = [
      'matchMedia("(prefers-reduced-motion: reduce)");',
      "window.matchMedia(`(prefers-color-scheme: dark)`);",
      'matchMedia("(pointer: coarse)");',
      'matchMedia("(display-mode: standalone)");',
      'matchMedia("(scripting: enabled)");',
    ];
    expect(reportedBy("size-query", [...asked, ...kept].join("\n"))).toEqual([
      1, 2, 3, 4, 5, 6, 8, 9,
    ]);
  });
});
