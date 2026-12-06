import { describe, expect, it } from "vitest";
import { allowedSignalFailures, isSignallingSource, rawSignalCalls } from "./signal-paths.ts";

const calls = (file: string, text: string) => rawSignalCalls(file, text).map((c) => c.call);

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
  const imports = [
    'import { execFile, spawn as sp } from "node:child_process";',
    'import cp, { fork } from "child_process";',
    'import * as ns from "node:child_process";',
    'import { promisify } from "node:util";',
    "const run = promisify(execFile);",
  ];

  it("lets the checks' start list name child_process as data where it's allowed, and nowhere else", () => {
    const list = "scripts/child-process.ts";
    const names =
      'export const CHILD_PROCESS_MODULES = ["child_process", "node:child_process"] as const;';
    expect(rawSignalCalls(list, names)).toEqual([]);
    expect(allowedSignalFailures(list, names)).toEqual([]);
    expect(isSignallingSource(list, names)).toBe(false);
    expect(rawSignalCalls(list, `${names}\nconst m = require("child_process");`)).toEqual([
      loaded(2),
    ]);
    expect(rawSignalCalls("a.ts", names)).toEqual([loaded(1), loaded(1)]);
  });

  it("counts an unfollowed start, or child_process loaded, as a signalling source", () => {
    expect(isSignallingSource("a.ts", `${imports[0]}\nconst ef = execFile;`)).toBe(true);
    expect(isSignallingSource("a.ts", 'const cp = require("child_process");')).toBe(true);
    expect(isSignallingSource("a.ts", `${imports[0]}\nexecFile("ls", ["-A"]);`)).toBe(false);
  });
});

describe("kills by a process started to send them", () => {
  it("counts a whole-file entry once, so its own count holds", () => {
    expect(allowedSignalFailures("scripts/signal-paths.test.ts", "const a = 1;\n")).toEqual([]);
  });

  it("allows host-guard's cap no systemctl kill or stop, since it runs no scope of its own", () => {
    const cap = "packages/host-guard/src/cap.ts";
    const kill = 'output("systemctl", ["--user", "kill", `--signal=${signal}`, unit]);';
    const stop = 'output("systemctl", ["--user", "stop", unit], STOP_GRACE_MS + STEP_TIMEOUT_MS);';
    expect([calls(cap, kill), calls(cap, stop)]).toEqual([["systemctl kill"], ["systemctl kill"]]);
    expect(calls(cap, "process.kill(pid);")).toEqual(["process.kill"]);
  });
});

describe("signalling sources", () => {
  it("counts a chokepoint, a raw call and a call through a chokepoint", () => {
    expect(isSignallingSource("packages/host-guard/src/signal.ts", "")).toBe(true);
    expect(isSignallingSource("a.ts", "signalGroup(child, 'SIGTERM');")).toBe(true);
    expect(isSignallingSource("a.ts", "rebindHolder(proof);")).toBe(true);
    expect(isSignallingSource("a.ts", "signalOwnChild(child, 'SIGINT');")).toBe(true);
    const scope = 'execFile(file, args, { env, timeout, encoding: "utf8" }, done);';
    expect(rawSignalCalls("packages/host-guard/src/scope.ts", scope)).toEqual([]);
    expect(isSignallingSource("packages/host-guard/src/scope.ts", scope)).toBe(true);
    expect(isSignallingSource("scripts/signal-paths.test.ts", 'const s = "kill -9 -1";')).toBe(
      false,
    );
    expect(isSignallingSource("a.ts", "await rebindHolderSocket(holder);")).toBe(true);
    expect(
      ["startHolderWith", "rebindHolderWith", "killHolderAt", "rebindHolderAt"].filter(
        (name) => !isSignallingSource("a.ts", `${name}(x);`),
      ),
    ).toEqual([]);
    // Its never-ready path kills, so a caller of it is changed only in a sandbox too.
    expect(isSignallingSource("a.ts", "await startHolder({ binary, root, spec, env });")).toBe(
      true,
    );
  });

  it("counts the holder client's requests to signal, close or respawn, and not a hang-up", () => {
    const requests = [
      "async signal(signal: HolderSignal, options?: RequestOptions): Promise<void> {",
      "async respawn(spec: HolderProcessSpec, options?: RequestOptions): Promise<void> {",
      "async close(options?: RequestOptions): Promise<void> {",
    ];
    const others = [
      "async close(): Promise<void> {",
      "void reset().finally(() => connection.hangUp());",
      "await client.paste(paste, options);",
    ];
    expect([
      requests.filter((code) => !isSignallingSource("a.ts", code)),
      others.filter((code) => isSignallingSource("a.ts", code)),
    ]).toEqual([[], []]);
  });

  it("doesn't count a file that only mentions one", () => {
    expect(isSignallingSource("a.ts", "// signalGroup(child)\nconst x = 'killHolder';")).toBe(
      false,
    );
  });
});
