import { execFileSync } from "node:child_process";
import { mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { afterAll, describe, expect, it } from "vitest";

const repo = fileURLToPath(new URL("..", import.meta.url));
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
  it("flags every signal outside host-guard, and no process start, tmux's or another's", () => {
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
function reportedBy(rule: string, source: string): number[] {
  const config = join(dir, `${rule}.json`);
  writeFileSync(
    config,
    JSON.stringify({
      jsPlugins: [join(repo, "scripts/lint-plugin.ts")],
      rules: { [`bazhen/${rule}`]: "error" },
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
  'import { spawnGroup, runBounded, isAlive } from "@bazhen/host-guard";',
  'import * as hg from "@bazhen/host-guard";',
  'import { runIn } from "../packages/host-guard/src/index.ts";',
  'import { runOwned } from "@bazhen/host-guard/cap";',
  'import { promisify } from "node:util";',
  'import util from "node:util";',
  'import { createRequire } from "node:module";',
  'import type { ChildProcess } from "node:child_process";',
  "declare const require: (id: string) => unknown;",
  "declare const module: { require(id: string): unknown };",
];

/** Each a start, or child_process or host-guard, reached other than by a call the rule reads. */
const UNFOLLOWED = [
  "export const seams = { spawn };",
  "export const renamed = { run: spawnGroup };",
  "export const relative = [runIn];",
  "export const exportedRun = promisify(execFile);",
  "export const exportedAlias = spawn;",
  "const alias = execFileSync; export const passed = [alias];",
  "export const whole = cp;",
  "export const uncalled = cp.spawn;",
  "export const { execSync } = cp;",
  "export const bound = hg.spawnGroup.bind(null);",
  "export const defaulted = [cpd];",
  "export const renamedDefault = [cpx];",
  "export const nested = cpd.default;",
  "export const subpath = [runOwned];",
  "import qualified = cp.execFile;",
  "export { fork };",
  "export default runBounded;",
  'Reflect.apply(execFile, null, ["git", []]);',
  'Reflect.apply(runBounded, null, ["git"]);',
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
  'void import("@bazhen/host-guard");',
  'require("@bazhen/host-guard/cap");',
  'export { spawn as launch } from "child_process";',
  'export { spawnGroup as group } from "@bazhen/host-guard";',
  'export * from "node:child_process";',
  'export * as everything from "@bazhen/host-guard";',
  'import cpr = require("node:child_process");',
  'import hgr = require("@bazhen/host-guard");',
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
  "isAlive(1); hg.isAlive(1); void hgr;",
  'spawnGroup("git", []); hg.runBounded("git"); runIn("git");',
  'void cpd.spawn("git"); void fork("x"); void cpr;',
  'export const named = ["child_process", "node:child_process"].includes("node:child_process");',
  'require("node:fs"); void import("node:fs");',
  'export { isAlive } from "@bazhen/host-guard";',
  'export type { ChildProcess as Child } from "node:child_process";',
  'export { type spawn as InlineSpawnType } from "node:child_process";',
  'export type { spawn as SpawnType } from "node:child_process";',
  'export type * from "node:child_process";',
  'import type cpTyped = require("node:child_process");',
  'export const isStart = typeof spawn === "function" && typeof cp === "object";',
  'runBounded.apply(null, ["git"]);',
  'const viaUtil = util.promisify(execFile); void viaUtil("git", []);',
  "export const applied = (argv: string[]) => runBounded.apply(null, argv);",
  "export const spread = (argv: [string]) => spawnGroup(...argv);",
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

const unheard = (source: string) => reportedBy("stdio-guard", source);

describe("the stdio-guard rule", () => {
  it("flags each async start not wrapped in heard where it is made, by whatever name it is bound", () => {
    expect(
      unheard(
        [
          'import { execFile, spawn as sp, fork, execFileSync, type ChildProcess } from "node:child_process";',
          'import * as cp from "child_process";',
          'import cpd from "node:child_process";',
          'import { promisify } from "node:util";',
          'import { heard } from "@bazhen/host-guard";',
          "const run = promisify(execFile);",
          "const ef = cp.execFile;",
          'execFile("ps", [], () => {});',
          'sp("ps", []);',
          'fork("x.js");',
          'void run("ps", []);',
          'ef("ps", [], () => {});',
          'cp.spawn("ps", []);',
          'cpd.exec("ps", () => {});',
          'const c = heard(sp("ps", [])).unref();',
          'heard(execFile("ps", [], () => {}));',
          'void heard(run("ps", []));',
          'heard(cp.spawn("ps", []));',
          'execFileSync("ps", []);',
          'cp.spawnSync("ps", []);',
          'other(execFile("ps", [], () => {}));',
          'heard(execFile("ps", [], () => {}), 1);',
          "declare const other: (c: ChildProcess, n?: number) => void;",
          "void c;",
        ].join("\n"),
      ),
    ).toEqual([8, 9, 10, 11, 12, 13, 14, 21, 22]);
  });

  it("flags each use of a start it can't follow to a heard call, and a heard that isn't host-guard's binding", () => {
    expect(
      unheard(
        [
          'import { spawn, execFile, ChildProcess } from "node:child_process";',
          'import * as cp from "node:child_process";',
          'import { promisify } from "node:util";',
          'import { heard } from "./child.ts";',
          'import * as hg from "@bazhen/host-guard";',
          "declare const flag: boolean;",
          'spawn.call(null, "ps", []);',
          'spawn.apply(null, ["ps", []]);',
          "const o = { start: spawn };",
          '(0, spawn)("ps", []);',
          'void promisify(execFile)("ps", []);',
          "const pick = flag ? spawn : null;",
          "const { spawn: s2 } = cp;",
          'const r = require("node:child_process");',
          'void import("child_process");',
          'heard(spawn("ps", []));',
          'hg.heard(spawn("ps", []));',
          "const fake = (c: unknown) => c;",
          'fake(spawn("ps", []));',
          "export { execFile };",
          'cp["spawn"]("ps", []);',
          'const k = "spawn";',
          'cp[k]("ps", []);',
          'hg.heard(cp.spawn("ps", []));',
          "void [o, pick, s2, r, heard];",
          "const t = require(`node:child_process`);",
          "void t;",
          'function f(heard: (c: unknown) => unknown) { heard(spawn("ps", [])); }',
          'function g() { const heard = (c: unknown) => c; heard(cp.spawn("ps", [])); }',
          'function h(hg: { heard: (c: unknown) => unknown }) { hg.heard(spawn("ps", [])); }',
          "new ChildProcess();",
          "new cp.ChildProcess();",
          "declare const kept: ChildProcess;",
          "void [f, g, h, kept];",
        ].join("\n"),
      ),
    ).toEqual([7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 19, 20, 21, 23, 26, 28, 29, 30, 31, 32]);
  });
});

describe("the ws-loads-statically rule", () => {
  it("flags ws loaded other than by a static import, and neither a name nor a method given ws", () => {
    expect(
      reportedBy(
        "ws-loads-statically",
        [
          'import { WebSocket } from "ws";',
          'import { createRequire } from "node:module";',
          "declare const ws: WebSocket;",
          "declare function keepAlive(socket: WebSocket): void;",
          "keepAlive(ws);",
          'export const a = await import("ws");',
          "export const b = await import(`ws`);",
          'export const c = createRequire(import.meta.url)("ws");',
          'import d = require("ws");',
          "export { d };",
          'export const e = require.resolve("ws");',
          'export const f = module.require("ws");',
          'export const g = load("ws");',
          "const load = createRequire(import.meta.url);",
          'export const h = "wss://x".replace("ws", "http");',
          'export const i = "http://x".replace("http", "ws");',
          'export const j = ["ws", "wss"].includes("ws");',
        ].join("\n"),
      ),
    ).toEqual([6, 7, 8, 9, 11, 12, 13]);
  });
});
