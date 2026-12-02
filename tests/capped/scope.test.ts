// capped's scope mode, on a real user manager: what only systemd shows, a memory kill that ends
// the biggest process alone and runs that pass or fail on it. Runs only in CI's containment job,
// inside `make test-containment`'s own capped scope, and fails rather than passes outside one, so
// a runner that stops giving one can't turn it green.
//
// Each allocator stops itself at 1 GiB, so a cap that fails to fire costs the run that much and a
// failed assertion, never the runner's memory.

import { spawnSync } from "node:child_process";
import { existsSync, mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { afterAll, beforeAll, describe, expect, it, onTestFailed } from "vitest";
import { CAPPED_ENV, cappedScope } from "@bazhen/host-guard";
import { CAPPED_RAIL, COUNTED_KILLS_FLAG, OWN_SCOPE_FLAG } from "../../scripts/capped-contract.ts";

const root = fileURLToPath(new URL("../..", import.meta.url));
const [rail, railName] = CAPPED_RAIL;
const capped = [join(root, rail), railName];
// 16 MiB every 20 ms, exiting at 1 GiB: past a 128 MiB cap within a second.
const RUNAWAY =
  "const a = []; setInterval(() => a.length < 64 ? a.push(Buffer.alloc(16 << 20, 1)) : process.exit(0), 20)";
const FAILS = "capped: the run fails, though its command passed:";
const LEFT_SLEEP = "capped: stopped 1 process(es) its command left running: sleep ×1";
const OUTLIVES_RUNAWAY = `"${process.execPath}" -e '${RUNAWAY}'; exit 0`;
// What a run that builds capped through its rail is capped at. That build peaks near 128 MiB, so a
// run capped there can lose it to a memory kill before its command starts anything.
const BUILDS = "1G";

let dir: string;

beforeAll(() => {
  if (cappedScope() === undefined) {
    throw new Error(`this runner runs no capped scope: ${CAPPED_ENV}=${process.env[CAPPED_ENV]}`);
  }
  dir = mkdtempSync(join(tmpdir(), "bz-capped-scope-"));
  // Each run cleans capped's own crates and builds them again; this first one builds what they
  // build on, so a run below takes seconds, not minutes.
  const built = spawnSync(
    capped[0],
    [capped[1], "--memory", BUILDS, "--time", "1m", "--", "true"],
    {
      encoding: "utf8",
    },
  );
  if (built.status !== 0) throw new Error(`capped wouldn't build or run: ${built.stderr}`);
}, 300_000);

afterAll(() => rmSync(dir, { recursive: true, force: true }));

/** A run with a scope of its own, a sibling of the one this test runs in. */
const ownScope = (script: string) =>
  spawnSync(
    capped[0],
    [capped[1], OWN_SCOPE_FLAG, "--memory", "128M", "--time", "1m", "--", "sh", "-c", script],
    { encoding: "utf8" },
  );

/**
 * A run started outside this one's scope, so that it caps a scope of its own as a make target's
 * does, where the kernel kills only the biggest process and the command can pass regardless.
 */
const asTask = (memory: string, flags: string[], script: string) =>
  spawnSync(
    "systemd-run",
    ["--user", "--scope", "--quiet", "--collect", "--", ...capped, "--memory", memory].concat(
      ["--time", "1m"],
      flags,
      ["--", "sh", "-c", script],
    ),
    { encoding: "utf8" },
  );

// A run inside the task's run whose command starts a process in a session of its own, as a
// holder does, and which fails on it or not: the task's command passes regardless.
// It waits until the sleep leads its session, so the inner run's own count can't find it still in
// its group.
const startsSession = (flags: string) =>
  `"${capped[0]}" ${capped[1]} ${flags} --memory 128M --time 1m -- sh -c '` +
  `setsid sleep 30 & until [ "$(ps -o sid= -p $!)" -eq $! ]; do sleep 0.05; done'; exit 0`;

// How often a task's run, whose command starts an inner run with `flags` that starts a session,
// says a sleep was left running, and how the task's run ends. A test that fails on it prints all
// the task's run said. The inner run's rail builds capped inside the task's run.
const sessionOutcome = (flags: string) => {
  const task = asTask(BUILDS, [], startsSession(flags));
  onTestFailed(() => console.error(`the task's run said:\n${task.stderr}`));
  return { said: task.stderr.split(LEFT_SLEEP).length - 1, status: task.status };
};

/** The capped scopes the user manager still lists, but the one this test runs in. */
const scopesLeft = () => {
  const own = process.env[CAPPED_ENV]?.replace(/^systemd:/, "");
  const listed = spawnSync(
    "systemctl",
    ["--user", "list-units", "--all", "--no-legend", "--plain", "bazhen-capped-*"],
    { encoding: "utf8" },
  ).stdout;
  return listed
    .split("\n")
    .map((line) => line.trim().split(/\s+/)[0] ?? "")
    .filter((unit) => unit !== "" && unit !== own);
};

describe("capped in a scope of its own", () => {
  it("loses only its biggest process to the memory cap, and fails on it", () => {
    const mark = join(dir, "went-on");
    // sh says it lost the runaway; the test reads that from the mark.
    const script = `exec 2>/dev/null; "${process.execPath}" -e '${RUNAWAY}'; touch "${mark}"`;
    const run = ownScope(script);
    expect({ status: run.status, wentOn: existsSync(mark) }).toEqual({ status: 1, wentOn: true });
    expect(run.stderr).toContain(`${FAILS} its memory cap killed a process in it`);
  });

  it("fails a run whose command passed after a memory kill in its own scope", () => {
    expect(asTask("128M", [], OUTLIVES_RUNAWAY)).toMatchObject({
      status: 1,
      stderr: expect.stringContaining(`${FAILS} its memory cap killed a process in it`),
    });
  });

  // Said once either way: by the task's run, which then fails, or by the inner run that stopped
  // it, so the task's run finds nothing left.
  it("leaves what a run without a scope of its own started to the task's", () => {
    expect(sessionOutcome("")).toEqual({ said: 1, status: 1 });
  });

  it("ends what a run with a scope of its own started", () => {
    expect(sessionOutcome(OWN_SCOPE_FLAG)).toEqual({ said: 1, status: 0 });
  });

  it("passes a run that counts its memory kills after one in its own scope", () => {
    expect(asTask("128M", [COUNTED_KILLS_FLAG], OUTLIVES_RUNAWAY)).toMatchObject({
      status: 0,
      stderr: expect.stringContaining("capped: killed 1 process(es) at the 128 MiB memory cap"),
    });
  });

  // systemd-run expands a scope command's ${…} by default from systemd 259, as this runner's does,
  // and a probe it rewrote would leave the run a watchdog in this test's scope.
  it("runs its command as given in a scope of its own, with no ${…} expanded", () => {
    const own = process.env[CAPPED_ENV]?.replace(/^systemd:/, "");
    const run = ownScope('x=kept; echo "got ${x}"; cat /proc/self/cgroup');
    const [said, cgroup = ""] = run.stdout.split("\n");
    expect({ status: run.status, said, unit: cgroup.split("/").pop() }).toEqual({
      status: 0,
      said: "got kept",
      unit: expect.stringMatching(/^bazhen-capped-.+\.scope$/),
    });
    expect(cgroup).not.toContain(`/${own}`);
  });

  it("leaves no scope behind, whether its command passed, failed or was killed", () => {
    // Each names the scope it ran in first. The failed one leaves a sleep in a session of its own,
    // which only stopping the scope ends, its output elsewhere: one holding this test's pipe would
    // keep the run from returning until it ended, and its scope with it.
    const runs = [
      "exit 0",
      "setsid sleep 30 </dev/null >/dev/null 2>&1 & exit 1",
      `"${process.execPath}" -e '${RUNAWAY}'`,
    ].map((command) => ownScope(`cat /proc/self/cgroup; ${command}`));
    const units = runs.map((run) => run.stdout.split("\n")[0]?.split("/").pop());
    expect(units).toEqual(Array(3).fill(expect.stringMatching(/^bazhen-capped-.+\.scope$/)));
    expect(runs.map((run) => run.status === 0)).toEqual([true, false, false]);
    expect(scopesLeft().filter((unit) => units.includes(unit))).toEqual([]);
  });
});
