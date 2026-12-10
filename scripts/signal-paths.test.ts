import { describe, expect, it } from "vitest";
import { allowedSignalFailures, rawSignalCalls } from "./signal-paths.ts";

describe("raw signal calls in TypeScript", () => {
  it("reads an alias, a division and a start's arguments after a long stretch of object keys", () => {
    const keys = Array.from({ length: 20_000 }, (_, i) => `  k${i}: v${i},`);
    const source = [
      "const o = {",
      ...keys,
      "};",
      "const p: NodeJS.Process = process;",
      "p.abort();",
      "n = a! / b; child.kill(); m = c / d;",
    ].join("\n");
    expect(rawSignalCalls("a.ts", source).map((c) => c.line)).toEqual([20_004, 20_005]);
  });
});

const loaded = (line: number) => ({
  line,
  call: "child_process named outside an import",
  unfollowed: true,
});

describe("starts the scan can't follow to a call", () => {
  it("lets the checks' start list name child_process as data where it's allowed, and nowhere else", () => {
    const list = "scripts/child-process.ts";
    const names =
      'export const CHILD_PROCESS_MODULES = ["child_process", "node:child_process"] as const;';
    expect(rawSignalCalls(list, names)).toEqual([]);
    expect(allowedSignalFailures(list, names)).toEqual([]);
    expect(rawSignalCalls(list, `${names}\nconst m = require("child_process");`)).toEqual([
      loaded(2),
    ]);
    expect(rawSignalCalls("a.ts", names)).toEqual([loaded(1), loaded(1)]);
  });
});

describe("kills by a process started to send them", () => {
  it("counts a whole-file entry once, so its own count holds", () => {
    expect(allowedSignalFailures("scripts/signal-paths.test.ts", "const a = 1;\n")).toEqual([]);
  });
});

describe("a program's arguments as separate literals", () => {
  it("reads them to the end of the statement alone, and a wrapper's verb outside any call", () => {
    const sources = [
      'execFileSync("systemctl", ["--user", "show", "-p", "ActiveState", "--value", "--no-pager", unit]);',
      'const a = "systemctl"; const b = ["--user", "show", "x", "y", "z", "kill"];',
      'const e = "env"; const f = ["A=1", "B=2", "C=3", "D=4", "pkill"];',
      'systemctl([describe("stop")]);',
    ];
    expect(sources.map((source) => rawSignalCalls("a.ts", source))).toEqual([[], [], [], []]);
  });
});
