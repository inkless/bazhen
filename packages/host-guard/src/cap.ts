// Whether a process runs inside a capped run, the Rust capped's (crates/bazhen-capped): so a
// test that runs away dies alone, the vitest setup refuses to start outside one.
//
// Where a systemd user manager can cap a run, a capped run's command runs in a scope of its own in
// one slice every capped run shares, and the kernel says whether a process is in one. Elsewhere a
// watched run hands its children a variable naming its watchdog, which counts only when it names
// a live ancestor and only where systemd can't cap, so setting it by hand is no way round.

import { execFile, execFileSync } from "node:child_process";
import { totalmem } from "node:os";
import {
  PROBE_SCRIPT,
  cgroupOf,
  parseProbe,
  readText,
  scopeArgs,
  systemdVersion,
  uniqueUnit,
  type ProbeReading,
} from "./scope.ts";
import { heard } from "./child.ts";
import { isAlive } from "./signal.ts";

export interface Cap {
  readonly memory: number;
  readonly timeMs: number;
}

export type Verdict = { readonly ok: true } | { readonly ok: false; readonly why: string };

export const SLICE = "bazhen-tests.slice";
/** Begins the name of each scope a capped run starts. */
export const CAPPED_UNIT_PREFIX = "bazhen-capped-";
const UNIT = new RegExp(`^${CAPPED_UNIT_PREFIX}[\\w-]+\\.scope$`);
/**
 * The oldest systemd under which capped runs a scope (`probe.rs`): its scopes pass
 * `--expand-environment=no`, which systemd-run takes from 254, one past the terminal scopes'
 * `MIN_SYSTEMD`. Below it capped falls back to a watchdog, whose variable counts only where this
 * check finds systemd can't cap, so the two must agree.
 */
export const CAPPED_MIN_SYSTEMD = 254;
const MIB = 1024 ** 2;
const STEP_TIMEOUT_MS = 10_000;
/** Names the variable a capped run hands its children: `<mode>:<unit or watchdog pid>`. */
export const CAPPED_ENV = "BZ_CAPPED";

// Whole MiB: a multiple of every page size, so a cap reads back from the kernel as it was set.
const wholeMib = (bytes: number) => Math.floor(bytes / MIB) * MIB;

/** What all capped runs together may use: most of the machine, never all of it. */
export const sliceMemory = (total = totalmem()) => wholeMib(total * 0.6);

/**
 * The memory cap of the capped scope this process runs in, read from the kernel rather than the
 * environment, which anything can set; undefined outside one.
 */
export function cappedScope(read = readText): number | undefined {
  const path = cgroupOf(read("/proc/self/cgroup") ?? "");
  const parts = path?.split("/") ?? [];
  if (!UNIT.test(parts.at(-1) ?? "") || parts.at(-2) !== SLICE) return undefined;
  const max = Number(read(`/sys/fs/cgroup${path}/memory.max`)?.trim());
  return Number.isSafeInteger(max) && max > 0 ? max : undefined;
}

/** A `/proc/<pid>/stat`'s fields after the command, whose parens may hold spaces and parens. */
const statFields = (text: string) => text.slice(text.lastIndexOf(")") + 2).split(" ");

/** A `/proc/<pid>/stat`'s parent pid: the second field after the command's closing paren. */
export const statParent = (text: string) => Number(statFields(text)[1]);

function parentOf(pid: number): number | undefined {
  if (process.platform === "linux") {
    const stat = readText(`/proc/${pid}/stat`);
    return stat === undefined ? undefined : statParent(stat);
  }
  try {
    const ppid = Number(
      execFileSync("ps", ["-o", "ppid=", "-p", String(pid)], { encoding: "utf8" }),
    );
    return Number.isInteger(ppid) ? ppid : undefined;
  } catch {
    return undefined;
  }
}

/** Whether `pid` is an ancestor of this process, walking parent pids up to init. */
export function isAncestor(pid: number, parent = parentOf, self = process.pid): boolean {
  const seen = new Set<number>();
  for (let at = parent(self); at !== undefined && at > 1 && !seen.has(at); at = parent(at)) {
    if (at === pid) return true;
    seen.add(at);
  }
  return false;
}

/**
 * The watchdog a watched run hands its children, if the variable names a live ancestor of this
 * process: one left over from another run, or set by hand, names some other process.
 */
export function fallbackWatchdog(
  env: NodeJS.ProcessEnv,
  alive = isAlive,
  ancestor: (pid: number) => boolean = isAncestor,
): number | undefined {
  const pid = Number(/^fallback:(\d+)$/.exec(env[CAPPED_ENV] ?? "")?.[1]);
  return Number.isInteger(pid) && pid > 1 && alive(pid) && ancestor(pid) ? pid : undefined;
}

export function scopeArgv(unit: string, cap: Cap, command: string, args: readonly string[]) {
  return [
    // A run knows only that its probe passed: that systemd is at least CAPPED_MIN_SYSTEMD.
    ...scopeArgs(
      unit,
      SLICE,
      [
        `MemoryMax=${cap.memory}`,
        "MemorySwapMax=0",
        "OOMPolicy=continue",
        `RuntimeMaxSec=${Math.ceil(cap.timeMs / 1000)}`,
        "TimeoutStopSec=10",
        // A scope that failed (timed out, or killed) would otherwise stay listed until reset.
        "CollectMode=inactive-or-failed",
      ],
      CAPPED_MIN_SYSTEMD,
    ),
    command,
    ...args,
  ];
}

/** Whether a probe's reading shows systemd enforcing the caps it was asked for. */
export function judgeProbe(
  cap: Cap,
  slice: number,
  got: ProbeReading & { readonly version?: number | undefined },
): Verdict {
  if (got.version === undefined) return { ok: false, why: "systemd-run is missing" };
  if (got.version < CAPPED_MIN_SYSTEMD) {
    return { ok: false, why: `systemd ${got.version} is older than ${CAPPED_MIN_SYSTEMD}` };
  }
  const want = [
    ["memory.max", got.memory, cap.memory],
    ["memory.swap.max", got.swap, 0],
    [`the slice's memory.max`, got.slice, slice],
    [`the slice's memory.swap.max`, got.sliceSwap, 0],
  ] as const;
  for (const [name, value, expected] of want) {
    if (value?.trim() !== String(expected)) {
      return {
        ok: false,
        why: `a probe scope's ${name} reads ${value?.trim() ?? "nothing"}, not ${expected}`,
      };
    }
  }
  return { ok: true };
}

function output(
  command: string,
  args: readonly string[],
  timeout = STEP_TIMEOUT_MS,
): Promise<string | undefined> {
  return new Promise((done) => {
    heard(
      execFile(command, args, { timeout }, (error, stdout) =>
        done(error === null ? stdout : undefined),
      ),
    );
  });
}

const unitName = () => uniqueUnit(`${CAPPED_UNIT_PREFIX}${process.pid}`);

/**
 * Whether systemd enforces `cap` here: it sets the shared slice's cap, then starts a scope like a
 * real one and reads the caps from inside it. A user manager without the memory controller takes
 * `MemoryMax` and enforces nothing, and only reading it back tells the two apart.
 */
export async function probeSystemd(cap: Cap, slice = sliceMemory()): Promise<Verdict> {
  const version = systemdVersion((await output("systemd-run", ["--version"])) ?? "");
  if (version === undefined) return judgeProbe(cap, slice, {});
  if (version < CAPPED_MIN_SYSTEMD) return judgeProbe(cap, slice, { version });
  const set = await output("systemctl", [
    "--user",
    "set-property",
    "--runtime",
    SLICE,
    `MemoryMax=${slice}`,
    "MemorySwapMax=0",
  ]);
  if (set === undefined) return { ok: false, why: `systemctl couldn't set ${SLICE}'s cap` };
  const probe = { memory: cap.memory, timeMs: STEP_TIMEOUT_MS };
  const read = await output(
    "systemd-run",
    scopeArgv(unitName(), probe, process.execPath, ["-e", PROBE_SCRIPT]),
  );
  const reading = parseProbe(read ?? "");
  if (reading === undefined) return { ok: false, why: "a probe scope wouldn't start" };
  return judgeProbe(cap, slice, { version, ...reading });
}

export interface ModeDeps {
  readonly inScope: () => boolean;
  readonly watchdog: (env: NodeJS.ProcessEnv) => number | undefined;
  readonly probe: (cap: Cap) => Promise<Verdict>;
}

const realDeps: ModeDeps = {
  inScope: () => cappedScope() !== undefined,
  watchdog: (env) => fallbackWatchdog(env),
  probe: (cap) => probeSystemd(cap),
};

/**
 * Why this process can't count as inside a capped run, or undefined when it is. Under systemd
 * that is read from the kernel. The variable a watched run hands its children counts only when it
 * names a live ancestor, and only where systemd can't cap, so setting it by hand is no way round.
 */
export async function cappedRunRefusal(
  env: NodeJS.ProcessEnv,
  deps: ModeDeps = realDeps,
): Promise<string | undefined> {
  if (deps.inScope()) return undefined;
  if (deps.watchdog(env) === undefined) return "it isn't inside a capped run";
  const verdict = await deps.probe({ memory: 64 * MIB, timeMs: STEP_TIMEOUT_MS });
  return verdict.ok
    ? `${CAPPED_ENV} names a watchdog, but systemd can cap a run here, so it doesn't count`
    : undefined;
}
