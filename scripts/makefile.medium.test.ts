// Runs the installed make, GNU Make 3.81 on macOS and 4.x on Linux, on the root Makefile and on one
// carrying only its settings: the ARGS convention and `make help` hold as make runs them, not just
// as the standards check (crates/bazhen-standards/src/make.rs) reads the file. Only `make -n` runs
// the root's targets, which runs just the `$(MAKE)` lines, and those under -n too.

import { spawnSync } from "node:child_process";
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { afterAll, describe, expect, it } from "vitest";

const repo = fileURLToPath(new URL("..", import.meta.url));
const scratch = mkdtempSync(join(tmpdir(), "bz-makefile-"));
const root = readFileSync(join(repo, "Makefile"), "utf8");
// What a recipe appends to its own command: the words a person put in ARGS, unexpanded.
const OWN_ARGS = "$(value ARGS)";
// The root's settings: the lines that are no comment, .PHONY line, target or recipe, which the
// standards check pins.
const settings = root
  .split("\n")
  .filter((line) => line.trim() !== "" && !/^(?:#|\t|\.PHONY:|[a-z][a-z0-9-]*:)/.test(line));
// Fewer would leave the settings tests below running a Makefile without what they hold to.
if (settings.length !== 4) {
  throw new Error(`the root Makefile has ${settings.length} settings lines, not the four it pins`);
}

afterAll(() => rmSync(scratch, { recursive: true, force: true }));

/** What make prints for `args` in `cwd`, run as a person runs it, under no make of its own. */
function make(cwd: string, ...args: string[]): string {
  return makeWith({}, cwd, ...args);
}

/** What make prints for `args` in `cwd`, with `extra` in its environment. */
function makeWith(extra: Record<string, string>, cwd: string, ...args: string[]): string {
  const env: NodeJS.ProcessEnv = { ...process.env };
  for (const name of ["MAKEFLAGS", "MFLAGS", "MAKELEVEL", "MAKEOVERRIDES", "ARGS"])
    delete env[name];
  const run = spawnSync("make", args, { cwd, env: { ...env, ...extra }, encoding: "utf8" });
  expect(run.stderr).toBe("");
  return run.stdout;
}

/** The release builds `make -n <target>` would run. */
const builds = (target: string) =>
  make(repo, "-n", target)
    .split("\n")
    .filter((line) => line.startsWith("exec cargo build --release "))
    .map((line) => line.trimEnd());

describe("the root Makefile under make", () => {
  it("lists on `make help` the targets with a `##`, and no others", () => {
    const listed = [...make(repo, "help").matchAll(/^ {2}([a-z][a-z0-9-]*) /gm)].map(
      ([, name]) => name,
    );
    const documented = [...root.matchAll(/^([a-z][a-z0-9-]*):[^\n]*## /gm)].map(([, name]) => name);
    expect(listed.length).toBeGreaterThan(1);
    expect(new Set(listed)).toEqual(new Set(documented));
  });

  it("hands ARGS, quotes and `$` as written, to the named target's command and not its deps'", () => {
    const lines = make(repo, "-n", "test-bench", 'ARGS=-t "a $b"').trimEnd().split("\n");
    expect(
      lines.filter((line) => line.startsWith("exec cargo ")).map((line) => line.trimEnd()),
    ).toEqual([
      "exec cargo build --release --quiet --locked -p bazhen-hook -p bazhen-peer",
      "exec cargo build --release --quiet --locked -p bazhen",
    ]);
    expect(lines.at(-1)).toBe(
      "exec scripts/xtask.sh capped --memory 4G --time 10m -- scripts/xtask.sh bench-hook --check " +
        '-t "a $b"',
    );
  });

  // A client that isn't built makes the timed sh exit at once, quicker than any real run.
  it("builds the release hook client and CLI before either bench-hook target times them", () => {
    const both = [
      "exec cargo build --release --quiet --locked -p bazhen-hook -p bazhen-peer",
      "exec cargo build --release --quiet --locked -p bazhen",
    ];
    expect([builds("test-bench"), builds("bench-hook")]).toEqual([both, both]);
  });
});

describe("the Makefile's settings", () => {
  // `a` runs `b` as a dep and as a script would, and `b` prints the ARGS it got either way.
  const file = join(scratch, "Makefile");
  writeFileSync(
    file,
    [
      ...settings,
      ".PHONY: a b",
      "a:",
      "\t@$(MAKE) b",
      `\t@printf '<%s>' a ${OWN_ARGS} && env make b`,
      "b:",
      `\t@printf '<%s>' b ${OWN_ARGS} "$$ARGS" && echo`,
      "",
    ].join("\n"),
  );

  it("give ARGS to the named target alone: no dep's make, nor one its command starts, sees it", () => {
    expect(make(scratch, "a", "ARGS=--only 'x$' y")).toBe("<b><>\n<a><--only><x$><y><b><>\n");
  });

  it("reach a step scripts/check.sh is given with its ARGS, and no step after it", () => {
    const run = spawnSync("sh", [join(repo, "scripts/check.sh"), "b --only x,y", "b", "--"], {
      cwd: scratch,
      encoding: "utf8",
    });
    expect(run.stdout).toBe(
      "==> make b --only x,y\n<b><--only><x,y><>\n==> b --only x,y: ok\n" +
        "==> make b\n<b><>\n==> b: ok\nall 2 steps passed\n",
    );
  });

  it("run this make for $(MAKE), not a MAKE the environment sets", () => {
    expect(makeWith({ MAKE: "true" }, scratch, "a")).toBe("<b><>\n<a><b><>\n");
  });
});
