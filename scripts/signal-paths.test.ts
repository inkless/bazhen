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

/** Which of `sources`, each a TypeScript file of its own, a finding names a kill in. */
const killing = (sources: readonly string[], file = "a.ts") =>
  sources.filter((source) =>
    rawSignalCalls(file, source).some((c) => c.call.startsWith("a kill by ")),
  );

describe("a kill's target built in TypeScript", () => {
  const starts = [
    "execSync(`kill -9 ${pid}`);",
    "execSync(`kill ${pid}`);",
    "execSync(`kill -9 -- ${pid} 2>/dev/null`);",
    "execSync(`kill -9 '${pid}'`);",
    'execSync(`kill -9 "${pid}"`);',
    "execSync(`kill -9 ${ pid }`);",
    "execSync(`kill -9 ${p.pid}`);",
    "execSync(`kill -9 ${41}`);",
    "execSync(`kill -9 -${pid}`);",
    "execSync(`kill -9 $${pid}`);",
    "execSync(`kill -9 $$ ${pid}`);",
    "execSync(`kill ${sig} $$`);",
    "execSync(`kill -s ${sig} $$`);",
    "execSync(`kill $! > ${log}`);",
    "execSync(`echo ${name}; kill $!`);",
    "execSync(`kill${args}`);",
    "execSync(`k\\\nill ${pid}`);",
    "execSync(`pkill -f ${name}`);",
    "exec(`kill -9 ${pid}`, {}, done);",
    'spawn("sh", ["-c", `kill -9 ${pid}`]);',
    'execFileSync("bash", ["-c", `sudo kill -9 ${pid}`], {});',
    'runInShell("sh", ["-c", `kill -9 ${pid}`]);',
  ];

  it("counts every substitution in a template as unknown, however the program is started", () => {
    expect(killing(starts)).toEqual(starts);
  });

  it("counts one in a tagged or nested template, and in a line no start is handed", () => {
    const sources = [
      "$`kill -9 ${pid}`;",
      "String.raw`kill -9 ${pid}`;",
      "execSync(`kill -9 ${`${pid}`}`);",
      'execSync(`sh -c "kill -9 ${pid}"`);',
      "execSync(`${`kill -9 ${pid}`} && true`);",
      "const line = `kill -9 ${pid}`;",
    ];
    expect(killing(sources)).toEqual(sources);
  });

  it("counts what is joined to a string with +", () => {
    const sources = [
      'execSync("kill -9 " + pid);',
      'execSync("kill -9 $$" + pid);',
      'execSync("kill -9 $! " + (group ? "-" : "") + pid);',
      'execSync("kill" + " -9 " + pid);',
      'execSync("pkill" + " -f " + name);',
      'execSync(("kill $$ " + pid) + " 2>/dev/null");',
      'execSync(prefix + "kill $$");',
      "execSync(`kill $$ ` + `${pid}`);",
    ];
    expect(killing(sources)).toEqual(sources);
  });

  it("counts one in a line a variable holds on its way to a start", () => {
    const sources = [
      "const line = `${sudo} kill ${pid}`; execSync(line);",
      "const line = `${sudo} systemctl kill ${unit}`; execSync(line);",
      'const line: string = `${xargs} kill`;\nspawn("sh", ["-c", line]);',
    ];
    expect(killing(sources)).toEqual(sources);
  });

  it("counts a kill with an unknown target in a line that opens with a value, started or not", () => {
    const sources = [
      "const line = `${sudo} kill ${p.pid}`;",
      "const line = `${sudo} kill -9 1`;",
      "const line = `${dir}/kill -9 -1`;",
      "const line = `${ready} && pkill node`;",
      'const line = `${shell} -c "kill -9 -1"`;',
      'const line = sudo + " kill -9 -1";',
    ];
    expect(killing(sources)).toEqual(sources);
  });

  it("counts one a fixture file starts, and leaves the fixture's own text alone", () => {
    const file = "scripts/signal-paths.test.ts";
    expect(killing(starts, file)).toEqual(starts);
    expect(killing(["const line = `kill -9 ${pid}`;"], file)).toEqual([]);
  });

  it("leaves the shell's own variables, and a line that names no kill", () => {
    const sources = [
      "execSync('kill \"$pid\"');",
      "execSync('kill ${pid}');",
      "execSync(`sleep 9 & kill $!`);",
      "execSync(`pid=$!; kill \\${pid}`);",
      'execSync("kill $pid" + " 2>/dev/null");',
      "execSync(`echo ${name}`);",
      "const id = `kill-${name}`;",
      "const text = `${file}: a limit Node enforces with a kill`;",
      'const text = "outlived its kill" + name;',
    ];
    expect(killing(sources)).toEqual([]);
  });
});
