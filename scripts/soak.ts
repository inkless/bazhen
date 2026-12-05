// `make soak ARGS='[--profile gate|long-life|smoke] [--hours n] [--out dir] [--fault close-holder|slow-probe]…'`:
// a real daemon on holders, under design §12.4's load and churn, for hours, then the verdict of
// scripts/soak-judge.ts on what it recorded. `make soak ARGS='--judge <dir>'` judges a finished
// run's directory again. The long-life profile is the gate's without the daemon's restarts, so the
// one daemon's memory and echo are read over its whole life; a run whose daemon dies ends there.
//
// The load is 25 terminals: shells running scripts/soak-worker.ts (agent-stream replays, floods,
// idle shells and one that echoes) and a Claude Code agent on the fake model. The churn kills the
// daemon outright and restarts it, attaches views and detaches them, closes an idle shell and opens
// another, and makes the agent exit and respawns it. Two terminals stay viewed throughout, and
// keystrokes typed through one of them are timed until their echo. Every 30 s the driver samples
// the daemon, every holder over its own protocol (so also while the daemon is down), the
// terminals' states and the machine's PTYs; every few minutes it holds the churn and takes a
// settled sample, whose counts must be back at their baselines.
//
// Everything goes to the run's directory as it happens, as JSON lines, so a run cut short keeps its
// evidence: `events.jsonl` (the driver's), `workers/<name>.jsonl` (each worker's), `driver.log`,
// `daemon.log` (the daemon's, each line stamped as it arrived), then `verdict.json` and the
// report. Faults are recorded, never thrown: the run goes to its end and the judge reports them
// all. It runs only on a disposable host: its holders signal every process in their sessions as
// they close.
//
// The contract the judge relies on: names are never reused; `open` is recorded once the daemon has
// made the terminal; `close` before the close is asked for; and an attach's `t` is when its
// snapshot had arrived, so whatever a worker wrote a second before is in that snapshot or in the
// stream the attach then reads for seconds more.

import { type ChildProcessWithoutNullStreams, execFileSync, spawn } from "node:child_process";
import {
  appendFileSync,
  copyFileSync,
  createReadStream,
  existsSync,
  mkdirSync,
  openSync,
  readdirSync,
  readFileSync,
  readlinkSync,
  readSync,
  closeSync,
  statSync,
  writeFileSync,
} from "node:fs";
import { homedir, hostname, loadavg, userInfo } from "node:os";
import { basename, join, resolve } from "node:path";
import { performance } from "node:perf_hooks";
import { setImmediate as nextTurn } from "node:timers/promises";
import { fileURLToPath } from "node:url";
import { createInterface } from "node:readline";
import { parseArgs } from "node:util";
import headless from "@xterm/headless";
import { inSignalSandbox, isAlive } from "@bazhen/host-guard";
import { HISTORY_LINES, MAX_ROWS, ShellCommandResponse } from "@bazhen/protocol/web";
import { connectHolder } from "@bazhen/runtime-holder";
import { Daemon, type View } from "../tests/api/daemon.ts";
import { closeHolderAt, holderSockets } from "../tests/support/holder-close.ts";
import { startFakeModel, type FakeModel } from "../tests/api/fake-model.ts";
import { requireSignalSandbox } from "../tests/support/disposable-host.ts";
import { ptysInUse } from "../tests/support/ptys.ts";
import { isMain } from "./is-main.ts";
import {
  type DaemonSample,
  GATE,
  type HolderSample,
  type JudgeOptions,
  judge,
  type Load,
  type MarkerRun,
  markerRuns,
  report,
  type SoakEvent,
  type TerminalSample,
} from "./soak-judge.ts";
import { SOAK_SIZE } from "./soak-echo.ts";
import { markersIn, type Mode } from "./soak-worker.ts";

const SEC = 1_000;
const MIN = 60 * SEC;
const HOUR = 60 * MIN;
/** Every view's size, and so every terminal's: the first driving view sizes a shell. */
const SIZE = SOAK_SIZE;
const WORKER = fileURLToPath(new URL("soak-worker.ts", import.meta.url));
const ECHO = fileURLToPath(new URL("soak-echo.ts", import.meta.url));

export const PROFILES = ["gate", "long-life", "smoke"] as const;
export type ProfileName = (typeof PROFILES)[number];
const isProfile = (name: unknown): name is ProfileName => PROFILES.some((p) => p === name);

export interface Profile {
  readonly name: ProfileName;
  readonly hours: number;
  readonly warmupMs: number;
  readonly measureMs: number;
  /**
   * How often the daemon is killed and restarted, and how long it stays down each time, while
   * workers probe their holders; null for a daemon that lives the whole run.
   */
  readonly restart: { readonly everyMs: number; readonly downMs: number } | null;
  readonly rotateEveryMs: number;
  /** How long an attach reads the stream after its snapshot. */
  readonly attachHoldMs: number;
  readonly idleChurnEveryMs: number;
  readonly agentCycleEveryMs: number;
  readonly sampleEveryMs: number;
  readonly settleEveryMs: number;
  readonly seamEveryMs: number;
  readonly echoEveryMs: number;
  readonly worker: {
    readonly probeEveryMs: number;
    readonly linesPerSecond: number;
    readonly floodOnMs: number;
    readonly floodOffMs: number;
    readonly markerEveryMs: number;
  };
  /** How many terminals run each worker mode; one agent runs beside them. */
  readonly load: Readonly<Record<Mode, number>>;
  readonly judge: JudgeOptions;
}

/**
 * The smoke run's echo bar. The gate's 25 ms is for a host that runs the soak and nothing else;
 * the smoke run shares a test container's CPUs, so it judges echo only against a bar a broken or
 * stalled echo path misses.
 */
const SMOKE_ECHO_P99_MS = 250;
const MODES: readonly Mode[] = ["replay", "flood", "idle", "echo"];
const LOAD: Readonly<Record<Mode, number>> = { replay: 15, flood: 5, idle: 3, echo: 1 };

/**
 * The gate's profile, §12.4's rates over a warm-up hour and `hours` measured; the long-life one,
 * the gate's with the daemon never restarted; or the smoke run's, the same load with the churn
 * compressed, over minutes, judged with what only hours can show left unmeasured.
 */
export function profile(name: ProfileName, hours: number): Profile {
  const measureMs = Math.round(hours * HOUR);
  if (name === "long-life") {
    const gate = profile("gate", hours);
    const { restart: _, ...churn } = gate.judge.churnEveryMs;
    return {
      ...gate,
      name,
      restart: null,
      judge: { ...gate.judge, daemon: { lives: "one" }, churnEveryMs: churn },
    };
  }
  if (name === "gate") {
    return {
      name,
      hours,
      warmupMs: HOUR,
      measureMs,
      restart: { everyMs: 10 * MIN, downMs: 5 * SEC },
      rotateEveryMs: 5 * SEC,
      attachHoldMs: 3 * SEC,
      idleChurnEveryMs: MIN,
      agentCycleEveryMs: 5 * MIN,
      sampleEveryMs: 30 * SEC,
      settleEveryMs: 2.5 * MIN,
      seamEveryMs: 15 * SEC,
      echoEveryMs: SEC,
      worker: {
        probeEveryMs: 10 * SEC,
        linesPerSecond: 50,
        floodOnMs: MIN,
        floodOffMs: 5 * MIN,
        markerEveryMs: SEC,
      },
      load: LOAD,
      judge: {
        ...GATE,
        minMeasuredMs: measureMs,
        churnEveryMs: { restart: 10 * MIN, agent: 5 * MIN, idle: MIN },
      },
    };
  }
  return {
    name,
    hours,
    warmupMs: 2 * MIN,
    measureMs,
    restart: { everyMs: 3 * MIN, downMs: 5 * SEC },
    rotateEveryMs: 5 * SEC,
    attachHoldMs: 3 * SEC,
    idleChurnEveryMs: 30 * SEC,
    agentCycleEveryMs: 2 * MIN,
    sampleEveryMs: 15 * SEC,
    settleEveryMs: 45 * SEC,
    seamEveryMs: 10 * SEC,
    echoEveryMs: SEC,
    worker: {
      probeEveryMs: 10 * SEC,
      linesPerSecond: 50,
      floodOnMs: 20 * SEC,
      floodOffMs: MIN,
      markerEveryMs: SEC,
    },
    load: LOAD,
    judge: {
      ...GATE,
      minMeasuredMs: measureMs,
      sampleEveryMs: 15 * SEC,
      echoP99Ms: SMOKE_ECHO_P99_MS,
      churnEveryMs: { restart: 3 * MIN, agent: 2 * MIN, idle: 30 * SEC },
      requireAll: false,
    },
  };
}

export type Fault = "close-holder" | "slow-probe";
const FAULTS: readonly string[] = ["close-holder", "slow-probe"] satisfies Fault[];
const isFault = (f: string): f is Fault => FAULTS.includes(f);

export type SoakArgs =
  | { readonly judge: string }
  | {
      readonly profile: Profile;
      readonly out: string;
      readonly faults: readonly Fault[];
    };

const USAGE =
  `usage: make soak ARGS='[--profile ${PROFILES.join("|")}] [--hours n] [--out dir] ` +
  "[--fault close-holder|slow-probe]…' | make soak ARGS='--judge <dir>'";

/** The command line's run, or the directory to judge again. */
export function parseSoakArgs(args: readonly string[], now = new Date()): SoakArgs {
  const { values, positionals } = parseArgs({
    args: [...args],
    allowPositionals: true,
    options: {
      profile: { type: "string", default: "gate" },
      hours: { type: "string" },
      out: { type: "string" },
      fault: { type: "string", multiple: true, default: [] },
      judge: { type: "string" },
    },
  });
  if (positionals.length > 0) throw new Error(USAGE);
  if (values.judge !== undefined) return { judge: values.judge };
  const name = values.profile;
  if (!isProfile(name)) throw new Error(`no profile ${name}; ${USAGE}`);
  const hours = Number(values.hours ?? (name === "smoke" ? 0.2 : 24));
  if (!Number.isFinite(hours) || hours <= 0) throw new Error(`--hours takes a positive number`);
  const unknown = values.fault.filter((f) => !isFault(f));
  if (unknown.length > 0) throw new Error(`no fault ${unknown.join(", ")}; ${USAGE}`);
  const stamp = now.toISOString().replaceAll(/[:.]/g, "-");
  return {
    profile: profile(name, hours),
    out: resolve(values.out ?? `soak-${name}-${stamp}`),
    faults: values.fault.filter(isFault),
  };
}

/**
 * When a window that opened at `from` ends, recorded at `now`: never short of what was asked,
 * unless the daemon died, which ends it there.
 */
export const windowEnd = (from: number, measureMs: number, now: number, died: boolean) =>
  died ? now : Math.max(now, from + measureMs);

/**
 * Whether `value` is a record of a run's: a kind and a time. The driver and the workers wrote
 * them, so the rest is theirs to vouch for.
 */
function isEvent(value: unknown): value is SoakEvent {
  return (
    typeof value === "object" &&
    value !== null &&
    "kind" in value &&
    typeof value.kind === "string" &&
    "t" in value &&
    typeof value.t === "number"
  );
}

/** One JSON line as a record, or undefined for one torn or not a record: a run cut short. */
function asEvent(line: string): SoakEvent | undefined {
  try {
    const value: unknown = JSON.parse(line);
    return isEvent(value) ? value : undefined;
  } catch {
    return undefined;
  }
}

const isMarkerRuns = (value: unknown) =>
  Array.isArray(value) &&
  value.every(
    (run: unknown) =>
      Array.isArray(run) &&
      run.length === 2 &&
      Number.isSafeInteger(run[0]) &&
      Number.isSafeInteger(run[1]) &&
      run[0] <= run[1],
  );

/**
 * Every record of a run's directory, the driver's, the echo timer's and each worker's, read a line
 * at a time, so a run is held as its records and never also as its text. An attach whose markers
 * aren't runs, or that doesn't say when it was last read, would be judged wrong, not torn, so it
 * stops the read.
 */
export async function readRun(dir: string): Promise<SoakEvent[]> {
  const workers = join(dir, "workers");
  const files = [
    join(dir, "events.jsonl"),
    join(dir, "echo.jsonl"),
    ...(existsSync(workers)
      ? readdirSync(workers)
          .filter((f) => f.endsWith(".jsonl"))
          .map((f) => join(workers, f))
      : []),
  ];
  const events: SoakEvent[] = [];
  for (const file of files.filter((f) => existsSync(f))) {
    let number = 0;
    for await (const line of createInterface({
      input: createReadStream(file),
      crlfDelay: Infinity,
    })) {
      number++;
      const event = asEvent(line);
      if (event === undefined) continue;
      if (
        event.kind === "attach" &&
        !(isMarkerRuns(event.snapshot) && isMarkerRuns(event.stream))
      ) {
        throw new Error(`${file}:${number} is an attach whose markers aren't runs`);
      }
      if (event.kind === "attach" && typeof event.until !== "number") {
        throw new Error(`${file}:${number} is an attach that doesn't say when it was last read`);
      }
      if (event.kind === "sample" && typeof event.listed !== "number") {
        throw new Error(
          `${file}:${number} is a sample that doesn't say when it was listed, ` +
            "as runs recorded before samples did: run the soak again to judge it",
        );
      }
      events.push(event);
    }
  }
  return events;
}

/** A terminal like a browser's, with `bytes` written to it. */
async function rendered(bytes: Uint8Array, size: { cols: number; rows: number }) {
  const term = new headless.Terminal({
    ...size,
    scrollback: HISTORY_LINES + MAX_ROWS,
    allowProposedApi: true,
  });
  await new Promise<void>((done) => term.write(bytes, done));
  return term;
}

/**
 * A snapshot's text split at its cursor's line: the whole lines above it, each ending in a
 * newline, and what the cursor's line holds. That line's end is the stream's to write: a marker
 * the snapshot cut short there is finished by the stream, and one the snapshot cut between its CR
 * and its LF, the cursor back at the line's start, is ended by it. So the line goes before the
 * stream, whole, where the cursor stands.
 */
export async function splitAtCursor(
  bytes: Uint8Array,
  size: { cols: number; rows: number },
): Promise<{ above: string; line: string }> {
  const term = await rendered(bytes, size);
  const buffer = term.buffer.active;
  const row = buffer.baseY + buffer.cursorY;
  const above = Array.from(
    { length: row },
    (_, y) => `${buffer.getLine(y)?.translateToString(true) ?? ""}\n`,
  ).join("");
  // To the later of the cursor and the last cell written. A snapshot omits a row's trailing
  // blanks, so a marker it cut after its space has no cell for it, only a cursor past the text;
  // and text right of the cursor, a line cut between CR and LF, is the stream's to end.
  const current = buffer.getLine(row);
  let written = 0;
  for (let x = size.cols; x > 0 && written === 0; x--) {
    if (current?.getCell(x - 1)?.getChars()) written = x;
  }
  const line = current?.translateToString(false, 0, Math.max(buffer.cursorX, written)) ?? "";
  term.dispose();
  return { above, line };
}

/** The visible screen and cursor `bytes` draw, to compare cell by cell. */
export async function screenOf(
  bytes: Uint8Array,
  size: { cols: number; rows: number },
): Promise<string> {
  const term = await rendered(bytes, size);
  const buffer = term.buffer.active;
  const lines = Array.from(
    { length: term.rows },
    (_, y) => buffer.getLine(buffer.viewportY + y)?.translateToString(false) ?? "",
  );
  term.dispose();
  return [...lines, `cursor ${buffer.cursorX},${buffer.cursorY}`].join("\n");
}

/** What an attach saw: the markers in its snapshot, then in the stream after it. */
export async function attachMarkers(
  name: string,
  snapshot: Uint8Array,
  stream: Uint8Array,
  size: { cols: number; rows: number },
): Promise<{ snapshot: MarkerRun[]; stream: MarkerRun[] }> {
  const { above, line } = await splitAtCursor(snapshot, size);
  return {
    snapshot: markerRuns(markersIn(above, name)),
    stream: markerRuns(markersIn(line + Buffer.from(stream).toString("utf8"), name)),
  };
}

/**
 * How many times a settled sample reads each process's fds, keeping the least: a connection
 * passing through, the daemon polling a holder say, isn't a leak, and a leak is there every time.
 */
const SETTLED_READS = 5;
/** Longer than Node's HTTP server keeps an idle connection open, five seconds. */
const KEEP_ALIVE_MS = 6 * SEC;

/** How `leastFds` reads a process, waits between reads, and picks each wait. */
export interface FdReading {
  readonly use: (pid: number) => {
    fds: number | null;
    ptys: number | null;
    pidfds?: number | null;
    /** What each of its fds is, where the OS says. */
    targets?: readonly string[] | null;
  };
  /** The pids of a process's live children, or null where the OS won't say. */
  readonly children: (pid: number) => readonly number[] | null;
  readonly sleep: (ms: number) => Promise<unknown>;
  readonly random: () => number;
  /** This host's socket table, read at each of a parent's reads. */
  readonly sockets: () => SocketTable;
}

/** One read of a parent: its fds, the pidfds among them, and its children if they held still. */
interface ParentRead {
  readonly fds: number;
  readonly pidfds: number;
  /** Null for a read whose children came or went while its fds were read. */
  readonly children: readonly number[] | null;
  readonly targets: readonly string[] | null;
  readonly sockets: SocketTable | null;
}

/**
 * A process's fewest fds and PTY masters over its reads, its fds at each, and a parent's pidfds
 * and children.
 */
export interface LeastUse {
  readonly fds: number;
  readonly ptys: number;
  readonly reads: number[];
  /**
   * A parent's pidfds at the read `fds` is then from; null for a process that isn't one of the
   * parents, or where the OS names no pidfd.
   */
  readonly pidfds: number | null;
  /** Its children's pids at that read; null where they came or went at every read. */
  readonly children: readonly number[] | null;
  /** What each of a parent's fds is at that read; null where the OS won't say. */
  readonly targets: readonly string[] | null;
  /** The host's sockets, read right after that read's fds; null where they weren't read. */
  readonly sockets: SocketTable | null;
}

const sameChildren = (a: readonly number[], b: readonly number[]) =>
  a.length === b.length && a.every((pid) => b.includes(pid));

/**
 * Whether `now` is a better read of a parent than `best`: steady, then fewer fds, then fewer
 * children.
 */
function betterRead(now: ParentRead, best: ParentRead | undefined): boolean {
  if (best === undefined) return true;
  if ((now.children === null) !== (best.children === null)) return now.children !== null;
  if (now.fds !== best.fds) return now.fds < best.fds;
  return (now.children?.length ?? 0) < (best.children?.length ?? 0);
}

/**
 * Each of `pids`' fewest open fds and PTY masters, over `reads` reads, with its fds at each read;
 * none for one unreadable. The gaps between reads are random, from half a second to one and a
 * half: at a fixed gap the reads keep the phase of whatever the processes do on a timer, so a read
 * that catches the daemon's once-a-second poll of every holder has the next ones catch it too.
 *
 * Of each of `parents`, its fds, pidfds and children all come from one read, so a passing fd at
 * one read and a passing child at another can't add up to a pidfd with no child. Its children are
 * listed before and after its fds are read, and a read whose child came or went between them is
 * steady only in its fds and pidfds. The read is the steady one with the fewest fds, then the
 * fewest children; where no read is steady, the one with the fewest fds, with no children.
 */
export async function leastFds(
  pids: readonly number[],
  reads: number,
  {
    use = processUse,
    children = liveChildren,
    sleep: wait = sleep,
    random = Math.random,
    sockets = socketTable,
    parents = [],
  }: Partial<FdReading> & { readonly parents?: readonly number[] } = {},
): Promise<Map<number, LeastUse>> {
  const least = new Map<number, LeastUse>();
  /** Each parent's best read so far. */
  const best = new Map<number, ParentRead>();
  for (let i = 0; i < reads; i++) {
    if (i > 0) await wait(SEC / 2 + random() * SEC);
    for (const pid of pids) {
      const parent = parents.includes(pid);
      const before = parent ? children(pid) : null;
      const now = use(pid);
      const after = parent ? children(pid) : null;
      if (now.fds === null || now.ptys === null) continue;
      const was = least.get(pid);
      least.set(pid, {
        fds: Math.min(was?.fds ?? now.fds, now.fds),
        ptys: Math.min(was?.ptys ?? now.ptys, now.ptys),
        reads: [...(was?.reads ?? []), now.fds],
        pidfds: null,
        children: null,
        targets: null,
        sockets: null,
      });
      const held = now.pidfds ?? null;
      if (!parent || held === null) continue;
      const steady = before !== null && after !== null && sameChildren(before, after);
      const read = {
        fds: now.fds,
        pidfds: held,
        children: steady ? after : null,
        targets: now.targets ?? null,
        sockets: now.targets === undefined || now.targets === null ? null : sockets(),
      };
      if (betterRead(read, best.get(pid))) best.set(pid, read);
    }
  }
  for (const [pid, read] of best) {
    const found = least.get(pid);
    if (found !== undefined) least.set(pid, { ...found, ...read });
  }
  return least;
}

/**
 * The kinds of output a seam step tries a terminal of, one each: replays pause between turns,
 * floods between bursts, idle and echo shells between markers.
 */
const SEAM_GROUPS: readonly (readonly Load[])[] = [["replay"], ["flood"], ["idle", "echo"]];
/** How many times a seam step tries each terminal for output that pauses. */
const SEAM_ATTEMPTS = 5;
/** How long a closed shell's worker has to go before it counts as outliving its holder. */
const ORPHAN_AFTER_MS = 5 * SEC;

/** How many of the last round's attaches run at once. */
const FINAL_ATTACHES_AT_ONCE = 6;
const sleep = (ms: number) => new Promise((done) => setTimeout(done, ms));
export const sleepUntil = (at: number, now: () => number = Date.now) =>
  sleep(Math.max(0, at - now()));
/** How long a holder gets to answer: one that doesn't is missing from the sample, not its end. */
const timeout = () => AbortSignal.timeout(5 * SEC);

async function waitFor<T>(
  what: string,
  ms: number,
  read: () => T | undefined | Promise<T | undefined>,
  everyMs = 100,
) {
  const until = performance.now() + ms;
  for (;;) {
    const value = await read();
    if (value !== undefined) return value;
    if (performance.now() > until) throw new Error(`timed out waiting for ${what}`);
    await sleep(everyMs);
  }
}

/**
 * Why a settled sample wasn't taken: what ended the wait, a `/v1/state` that wasn't 200 among
 * them, and the terminals' states if the daemon answers them now.
 */
export async function unsettled(
  ended: unknown,
  state: () => Promise<{
    readonly shells: readonly { readonly state: string }[];
    readonly agents: readonly { readonly state: string }[];
  }>,
): Promise<string> {
  const states = await state().then(
    (now) => [...now.shells, ...now.agents].map((t) => t.state).join(" "),
    (error: unknown) => `unread: ${String(error)}`,
  );
  return `no settled sample: ${String(ended)} (${states})`;
}

/** What `watch` reads of a view. */
export interface Viewing {
  hasSnapshot(): boolean;
  snapshot(): Buffer;
  received(): Buffer;
}

/**
 * Lets every view read what has reached its socket. The soak reads its views on the thread that
 * also takes apart each attach it records, a flood's over a megabyte, so a view's newest bytes can
 * wait in its socket for a second or more; and a timer that fell due meanwhile runs before any
 * socket is read. Waiting two turns of the event loop takes it through a look at every socket
 * whatever phase it is awaited in: one is enough from a timer, but from an I/O callback the next
 * turn comes straight after, with no look between. So a view read or closed after it is read up
 * to when it was.
 */
export async function readArrived(): Promise<void> {
  await nextTurn();
  await nextTurn();
}

/**
 * A view's snapshot and the stream after it, read for `holdMs` once the snapshot has arrived, with
 * the attach's time, when it had, and when the stream was last read, both read on `now`. Every
 * marker written a second before the stream was last read is in the snapshot or the stream.
 */
export async function watch(
  view: Viewing,
  holdMs: number,
  now: () => number = Date.now,
): Promise<{ t: number; until: number; snapshot: Buffer; stream: Buffer }> {
  await waitFor("a view's snapshot", 10 * SEC, () => (view.hasSnapshot() ? true : undefined), 10);
  const t = now();
  await sleep(holdMs);
  await readArrived();
  const snapshot = view.snapshot();
  const stream = view.received().subarray(snapshot.length);
  return { t, until: now(), snapshot, stream };
}

/**
 * How many of a process's open files, by what each names, are PTY masters: the `ptmx` a PTY is
 * opened through, at `/dev/ptmx` or a devpts mount's own.
 */
export function ptyMasters(names: readonly string[]): number {
  return names.filter((name) => name === "/dev/ptmx" || name.endsWith("/pts/ptmx")).length;
}

/** How many of a process's open files, by what each names, are pidfds. */
export function pidfds(names: readonly string[]): number {
  return names.filter((name) => name === "anon_inode:[pidfd]").length;
}

/**
 * The parent pid in a process's `/proc/<pid>/stat`, read past its name, which may hold anything.
 */
export function parentIn(stat: string): number | null {
  const ppid = Number(stat.slice(stat.lastIndexOf(")") + 2).split(" ")[1]);
  return Number.isInteger(ppid) ? ppid : null;
}

/** A process's `/proc/<pid>/stat`, or nothing for one gone since the listing. */
function statOf(pid: string): string {
  try {
    return readFileSync(`/proc/${pid}/stat`, "utf8");
  } catch {
    return "";
  }
}

/** The pids whose parent is `pid`, unreaped ones included, or null off Linux. */
function liveChildren(pid: number): number[] | null {
  if (process.platform !== "linux") return null;
  return readdirSync("/proc")
    .filter((entry) => /^\d+$/.test(entry) && parentIn(statOf(entry)) === pid)
    .map(Number);
}

/** What each of a process's fds names, from /proc; one closed between the listing and the read names nothing. */
function fdTargets(pid: number): string[] {
  const dir = `/proc/${pid}/fd`;
  return readdirSync(dir).map((fd) => {
    try {
      return readlinkSync(join(dir, fd));
    } catch {
      return "";
    }
  });
}

/**
 * A process's resident memory, open fds, PTY masters and pidfds, or nulls where this OS won't say.
 */
function processUse(pid: number): {
  rss: number | null;
  fds: number | null;
  ptys: number | null;
  pidfds: number | null;
  targets: readonly string[] | null;
} {
  try {
    if (process.platform === "linux") {
      const status = readFileSync(`/proc/${pid}/status`, "utf8");
      const kib = Number(/^VmRSS:\s+(\d+)/m.exec(status)?.[1]);
      const targets = fdTargets(pid);
      return {
        rss: Number.isFinite(kib) ? kib * 1024 : null,
        fds: targets.length,
        ptys: ptyMasters(targets),
        pidfds: pidfds(targets),
        targets,
      };
    }
    // Each with a timeout: a hung one is ended, and costs one reading, not the run.
    const ps = execFileSync("ps", ["-o", "rss=", "-p", String(pid)], {
      encoding: "utf8",
      timeout: 5_000,
    });
    const lsof = execFileSync("lsof", ["-n", "-P", "-p", String(pid)], {
      encoding: "utf8",
      timeout: 5_000,
    });
    const kib = Number(ps.trim());
    // A line a file, under a header; its name last.
    const files = lsof.trim().split("\n").slice(1);
    return {
      rss: Number.isFinite(kib) ? kib * 1024 : null,
      fds: files.length,
      ptys: ptyMasters(files.map((line) => line.split(/\s+/).at(-1) ?? "")),
      pidfds: null,
      targets: null,
    };
  } catch {
    return { rss: null, fds: null, ptys: null, pidfds: null, targets: null };
  }
}

/** A settled daemon's pidfds, read with its fds, and its children's pids where they held still. */
function pidfdsOf(least: LeastUse | undefined) {
  if (least === undefined || least.pidfds === null) return {};
  return least.children === null
    ? { pidfds: least.pidfds }
    : { pidfds: least.pidfds, children: least.children };
}

/** A unix socket's bound path, "" for none, and whether it listens. */
export interface UnixSocket {
  readonly path: string;
  readonly listening: boolean;
}

/** What a process's sockets are, by inode. */
export interface SocketTable {
  readonly unix: ReadonlyMap<string, UnixSocket>;
  readonly tcp: ReadonlyMap<string, { readonly listening: boolean }>;
  /** The process at the other end of each unix socket, or why `ss` couldn't say. */
  readonly peers: ReadonlyMap<string, string> | { readonly unknown: string };
}

/** The names that would tell a reader whose host a path is on. */
export interface HostNames {
  /** The run's home, written `<home>`. */
  readonly home: string;
  /** The user's home, written `~`. */
  readonly userHome: string;
  /**
   * Each written as itself in brackets, wherever it stands between other than letters or digits:
   * the user's name, and the user's home's own name with it; the uid, but for root's 0, which
   * would take every other 0; and the hostname, and its first label, in any case.
   */
  readonly user: string;
  readonly uid: string;
  readonly host: string;
}

/** The flag in `/proc/net/unix` of a socket that accepts connections. */
const ACCEPTS = 0x1_00_00;

/** `/proc/net/unix`'s sockets: under a header, a line each, its inode 7th and its path 8th. */
export function unixSockets(text: string): Map<string, UnixSocket> {
  const sockets = new Map<string, UnixSocket>();
  for (const line of text.split("\n").slice(1)) {
    const [, , , flags, , , inode, ...path] = line.trim().split(/\s+/);
    if (flags === undefined || inode === undefined) continue;
    const listening = Math.floor(Number.parseInt(flags, 16) / ACCEPTS) % 2 === 1;
    sockets.set(inode, { path: path.join(" "), listening });
  }
  return sockets;
}

/** `/proc/net/tcp`'s sockets: under a header, a line each, its state 4th (0A listens), inode 10th. */
export function tcpSockets(text: string): Map<string, { listening: boolean }> {
  const sockets = new Map<string, { listening: boolean }>();
  for (const line of text.split("\n").slice(1)) {
    const fields = line.trim().split(/\s+/);
    const [state, inode] = [fields[3], fields[9]];
    if (state === undefined || inode === undefined) continue;
    sockets.set(inode, { listening: state === "0A" });
  }
  return sockets;
}

/**
 * From `ss -xapn`, the process at the other end of each unix socket: under a header, a line each,
 * its inode 6th, its peer's inode 8th, and its owner in `users:(("name",…))`.
 */
export function ssPeers(text: string): Map<string, string> {
  const ends = new Map<string, { peer: string; owner: string | undefined }>();
  for (const line of text.split("\n").slice(1)) {
    const fields = line.trim().split(/\s+/);
    const [inode, peer] = [fields[5], fields[7]];
    if (inode === undefined || peer === undefined) continue;
    const owner = /users:\(\("([^"]*)"/.exec(fields.slice(8).join(" "))?.[1];
    ends.set(inode, { peer, owner });
  }
  const peers = new Map<string, string>();
  for (const [inode, { peer }] of ends) {
    const owner = ends.get(peer)?.owner;
    if (owner !== undefined) peers.set(inode, owner);
  }
  return peers;
}

/** Why `ss` named no peers: not installed, or how it failed. */
export function ssFailure(error: unknown): string {
  const { code, status } = (error ?? {}) as { code?: unknown; status?: unknown };
  if (code === "ENOENT") return "ss not installed";
  if (typeof code === "string") return `ss failed: ${code}`;
  return typeof status === "number" ? `ss failed: exit ${status}` : "ss failed";
}

/** One of `/proc/net`'s socket tables, empty where it can't be read. */
function procNet(name: string): string {
  try {
    return readFileSync(`/proc/net/${name}`, "utf8");
  } catch {
    return "";
  }
}

/** What `ss` lists may run past Node's 1 MiB default: it pads every line to its widest. */
export const SS_MAX_BUFFER = 64 * 1024 * 1024;

function runSs(): string {
  return execFileSync("ss", ["-xapn"], {
    encoding: "utf8",
    maxBuffer: SS_MAX_BUFFER,
    timeout: 5_000,
  });
}

/** This host's sockets, from `/proc/net`, with their peers from one `ss`, or why it named none. */
export function socketTable(read = procNet, ss = runSs): SocketTable {
  let peers: SocketTable["peers"];
  try {
    peers = ssPeers(ss());
  } catch (error) {
    peers = { unknown: ssFailure(error) };
  }
  const tcp = new Map([...tcpSockets(read("tcp")), ...tcpSockets(read("tcp6"))]);
  return { unix: unixSockets(read("unix")), tcp, peers };
}

const escaped = (text: string) => text.replaceAll(/[.*+?^${}()|[\]\\]/g, String.raw`\$&`);
const trimmed = (dir: string) => dir.replace(/\/+$/, "");
const under = (path: string, dir: string) =>
  dir !== "" && (path === dir || path.startsWith(`${dir}/`));

/**
 * `path` with what would name the host taken out, for a verdict that may be shown anywhere: the
 * run's home as `<home>`, the user's home as `~`, and the user's name, uid and hostname as `<user>`,
 * `<uid>` and `<host>` wherever they stand between other than letters and digits.
 */
export function hostless(path: string, names: HostNames): string {
  const [home, userHome] = [trimmed(names.home), trimmed(names.userHome)];
  let [root, rest] = ["", path];
  if (under(path, home)) [root, rest] = ["<home>", path.slice(home.length)];
  else if (under(path, userHome)) [root, rest] = ["~", path.slice(userHome.length)];
  const [label = ""] = names.host.split(".");
  for (const [name, written, flags] of [
    [names.user, "<user>", "g"],
    [basename(userHome), "<user>", "g"],
    [names.uid === "0" ? "" : names.uid, "<uid>", "g"],
    [names.host, "<host>", "gi"],
    [label, "<host>", "gi"],
  ] as const) {
    if (name === "") continue;
    const alone = new RegExp(`(?<![A-Za-z0-9])${escaped(name)}(?![A-Za-z0-9])`, flags);
    rest = rest.replace(alone, written);
  }
  return root + rest;
}

function socketKind(inode: string, { unix, tcp, peers }: SocketTable, names: HostNames): string {
  const local = unix.get(inode);
  if (local !== undefined) {
    const at = local.path === "" ? "(no path)" : hostless(local.path, names);
    if (local.listening) return `unix ${at} listening`;
    return "unknown" in peers ? `unix ${at}` : `unix ${at} → ${peers.get(inode) ?? "?"}`;
  }
  const net = tcp.get(inode);
  if (net !== undefined) return `tcp ${net.listening ? "listening" : "connected"}`;
  return "socket";
}

function kindOf(target: string, table: SocketTable, names: HostNames): string {
  if (target === "") return "(closed)";
  const socket = /^socket:\[(\d+)\]$/.exec(target)?.[1];
  if (socket !== undefined) return socketKind(socket, table, names);
  const anon = /^anon_inode:\[?([^\]]*)\]?$/.exec(target)?.[1];
  if (anon !== undefined) return anon;
  if (target.startsWith("pipe:")) return "pipe";
  if (/^\/dev\/pts\/\d+$/.test(target)) return "/dev/pts";
  return hostless(target, names);
}

/**
 * A process's fds tallied by kind, from what each is: by kind, not by number, since a number
 * closed and opened again may be another kind. An anon inode by its name (`pidfd`, `eventpoll`), a
 * unix socket by its path and, where peers were read, the process at its other end; an fd closed
 * before it could be read as `(closed)`.
 */
export function kindsOf(
  targets: readonly string[],
  table: SocketTable,
  names: HostNames,
): Record<string, number> {
  const kinds: Record<string, number> = {};
  for (const target of targets) {
    const kind = kindOf(target, table, names);
    kinds[kind] = (kinds[kind] ?? 0) + 1;
  }
  return kinds;
}

/** `read`, or none where the OS won't say. */
function orNone(read: () => string): string {
  try {
    return read();
  } catch {
    return "";
  }
}

/** This host's names, for a run with its home at `home`; none for one the OS won't say. */
export function hostNames(home: string): HostNames {
  return {
    home,
    userHome: orNone(homedir),
    user: orNone(() => userInfo().username),
    uid: orNone(() => String(process.getuid?.() ?? "")),
    host: orNone(hostname),
  };
}

/** A settled daemon's fds by kind, at the read its fds came from; none off Linux. */
export function fdKindsOf(least: LeastUse | undefined, names: HostNames) {
  if (least === undefined || least.targets === null || least.sockets === null) return {};
  const fdKinds = kindsOf(least.targets, least.sockets, names);
  const { peers } = least.sockets;
  return "unknown" in peers ? { fdKinds, peersUnknown: peers.unknown } : { fdKinds };
}

/** One at a time: what holds it has the holders' connections, or the churn, to itself. */
class Lock {
  private tail: Promise<void> = Promise.resolve();
  async hold<T>(task: () => Promise<T>): Promise<T> {
    const run = this.tail.then(task);
    this.tail = run.then(
      () => {},
      () => {},
    );
    return run;
  }
}

/** What a churn step came to, when it didn't throw: done, or nothing it could do now. */
type Outcome = "done" | "skipped" | void;

/** Which of the churn's lanes a step takes. */
type Lane = "views" | "terminals" | "both";

interface Terminal {
  readonly name: string;
  readonly load: Load;
  terminalId: string;
  /** The worker's pid and when it started, once its record says so. */
  pid?: number;
  startedAt?: number;
  /** Set once the driver begins closing it: from then on its holder may go at any moment. */
  closing?: boolean;
  /** The holder's child, the shell, by the holder's latest word: it must go with its holder. */
  childPid?: number;
  /** The holder itself, by its latest word: it must go once its terminal is closed. */
  holderPid?: number;
}

/**
 * Which of a closed terminal's processes are still alive, by `alive`: its worker, its shell and
 * its holder, any of which, outliving the close, may hold its PTY open.
 */
export function outliving(
  terminal: Pick<Terminal, "pid" | "childPid" | "holderPid">,
  alive: (pid: number) => boolean,
): number[] {
  const pids = [terminal.pid, terminal.childPid, terminal.holderPid];
  return [...new Set(pids)].filter((pid): pid is number => pid !== undefined && alive(pid));
}

/**
 * What a step that failed on `terminal` comes to: nothing, when the driver itself was closing
 * that terminal under it, as the views lane's steps run beside the one closing idle shells. Any
 * other failure is the step's own, thrown again for the judge.
 */
export function closedUnder(terminal: { readonly closing?: boolean }, error: unknown): "skipped" {
  if (terminal.closing === true) return "skipped";
  throw error;
}

/** One soak run, from its first terminal to its verdict. */
class Soak {
  private daemon: Daemon | undefined;
  private model: FakeModel | undefined;
  private readonly terminals = new Map<string, Terminal>();
  private readonly counts = new Map<string, number>();
  private readonly idle: string[] = [];
  private agentId = "";
  private daemonUp = false;
  private daemonStartedAt = 0;
  private stopping = false;
  private readonly timers: NodeJS.Timeout[] = [];
  /** The churn's two lanes: views (rotating attaches, seams), and terminals (shells, agent). */
  private readonly viewsLane = new Lock();
  private readonly terminalsLane = new Lock();
  private readonly holders = new Lock();
  private readonly queued = new Set<string>();
  private rotation = 0;
  /** Each seam group's turn: which of its terminals the next seam step tries. */
  private readonly seamTurns = new Map<readonly Load[], number>();
  private readonly logOffsets = new Map<string, number>();
  private viewed: { name: string; view: View; at: number }[] = [];
  /** Whether a settled sample is being taken, which the regular samples keep out of. */
  private settling = false;
  private echo:
    | { process: ChildProcessWithoutNullStreams; lines: AsyncIterator<string> }
    | undefined;
  /** Set as the run stops its daemon, whose exit from then on is no death. */
  private stoppingDaemon = false;
  private daemonLogFailed = false;
  /** Settles true once a daemon nothing restarts has died. */
  private readonly died = Promise.withResolvers<boolean>();

  private readonly profile: Profile;
  private readonly out: string;
  private readonly faults: readonly Fault[];

  constructor(chosen: Profile, out: string, faults: readonly Fault[]) {
    this.profile = chosen;
    this.out = out;
    this.faults = faults;
  }

  private record(event: SoakEvent): void {
    appendFileSync(join(this.out, "events.jsonl"), `${JSON.stringify(event)}\n`);
  }

  private log(line: string): void {
    appendFileSync(join(this.out, "driver.log"), `${new Date().toISOString()} ${line}\n`);
  }

  private get live(): Daemon {
    if (this.daemon === undefined) throw new Error("no daemon");
    return this.daemon;
  }

  private nextName(load: Load): string {
    const n = (this.counts.get(load) ?? 0) + 1;
    this.counts.set(load, n);
    return `${load === "agent" ? "a" : load[0]}${n}`;
  }

  private byTerminal(id: string): Terminal | undefined {
    return [...this.terminals.values()].find((t) => t.terminalId === id);
  }

  async run(): Promise<number> {
    mkdirSync(join(this.out, "workers"), { recursive: true });
    writeFileSync(
      join(this.out, "profile.json"),
      `${JSON.stringify({ name: this.profile.name, hours: this.profile.hours, faults: this.faults })}\n`,
    );
    try {
      await this.begin();
      await this.soak();
    } catch (error) {
      this.log(`the run stopped early: ${String(error)}`);
    } finally {
      await this.end();
    }
    const verdict = judge(await readRun(this.out), this.profile.judge);
    writeFileSync(join(this.out, "verdict.json"), `${JSON.stringify(verdict, null, 2)}\n`);
    const text = report(verdict);
    writeFileSync(join(this.out, "verdict.txt"), `${text}\n`);
    console.log(text);
    return verdict.pass ? 0 : 1;
  }

  /** The daemon on holders, and the load. */
  private async begin(): Promise<void> {
    this.model = await startFakeModel();
    this.daemonStartedAt = Date.now();
    this.daemon = await Daemon.start({
      modelUrl: this.model.url,
      config: '[runtime]\ndefault = "holder"\n',
      logLines: (text) => this.keepDaemonLog(text),
    });
    this.daemonUp = true;
    if (this.profile.restart === null) this.endOnDeath(this.daemon);
    for (const mode of MODES) {
      for (let i = 0; i < this.profile.load[mode]; i++) await this.openWorker(mode);
    }
    await this.openAgent();
    await this.view();
    await this.startEcho();
  }

  /**
   * Records the death of a daemon nothing restarts, and when, and ends the run: what came after
   * would judge a daemon that is gone.
   */
  private endOnDeath(daemon: Daemon): void {
    void daemon.exited.then(({ code, signal }) => {
      if (this.stoppingDaemon) return;
      this.daemonUp = false;
      const why = signal === null ? `it exited with ${String(code)}` : `it was killed by ${signal}`;
      this.record({ kind: "daemon", t: Date.now(), up: false, why });
      this.log(`the daemon died: ${why}; ending the run`);
      this.died.resolve(true);
    });
  }

  /** The keystroke timer, a process of its own driving the echo shell's view. */
  private async startEcho(): Promise<void> {
    const e1 = this.terminals.get("e1");
    if (e1 === undefined) return;
    const w = this.profile.worker;
    const starts = [...this.terminals.values()]
      .filter((t) => t.load === "flood")
      .map((t) => t.startedAt ?? 0);
    const child = spawn(
      process.execPath,
      [
        ECHO,
        this.live.url,
        e1.terminalId,
        join(this.out, "echo.jsonl"),
        "--every",
        String(this.profile.echoEveryMs),
        "--flood-on",
        String(w.floodOnMs),
        "--flood-off",
        String(w.floodOffMs),
        "--flood-starts",
        starts.join(","),
      ],
      { env: { ...process.env, SOAK_COOKIE: await this.live.cookie() }, stdio: "pipe" },
    );
    child.stderr.on("data", (chunk: Buffer) => this.log(`echo: ${chunk.toString().trim()}`));
    child.on("exit", (code) => this.log(`the echo timer exited with ${String(code)}`));
    this.echo = {
      process: child,
      lines: createInterface({ input: child.stdout })[Symbol.asyncIterator](),
    };
    await this.echoSays("ready");
  }

  /** Tells the echo timer `command` and waits for its `answer`. */
  private async echoSays(answer: string, command?: string): Promise<void> {
    const echo = this.echo;
    if (echo === undefined) return;
    if (command !== undefined) echo.process.stdin.write(`${command}\n`);
    const said = await Promise.race([echo.lines.next(), sleep(30 * SEC).then(() => undefined)]);
    if (said?.value !== answer) {
      throw new Error(`the echo timer said ${String(said?.value)}, not ${answer}`);
    }
  }

  /** A shell running a worker in `mode`, under a name never used before. */
  private async openWorker(mode: Mode): Promise<string> {
    const daemon = this.live;
    const name = this.nextName(mode);
    const opened = await daemon.request("/v1/shells", {
      method: "POST",
      body: { idempotencyKey: `soak-${name}`, cwd: daemon.work },
    });
    const { terminalId } = ShellCommandResponse.parse(opened.body);
    const shell = (await daemon.state()).shells.find((s) => s.id === terminalId);
    if (!shell?.attachCommand?.startsWith("bazhen terminals attach")) {
      throw new Error(`${name} is not on the holder runtime: ${shell?.attachCommand ?? "none"}`);
    }
    const terminal: Terminal = { name, load: mode, terminalId };
    this.terminals.set(name, terminal);
    this.record({ kind: "open", t: Date.now(), name, load: mode });
    const w = this.profile.worker;
    const slow = this.faults.includes("slow-probe") && name === "r3" ? ["--slow-probe", "150"] : [];
    const argv = [
      process.execPath,
      WORKER,
      mode,
      name,
      join(this.out, "workers", `${name}.jsonl`),
      "--probe-every",
      String(w.probeEveryMs),
      "--lines-per-second",
      String(w.linesPerSecond),
      "--flood-on",
      String(w.floodOnMs),
      "--flood-off",
      String(w.floodOffMs),
      "--marker-every",
      String(w.markerEveryMs),
      ...slow,
    ];
    const view = await daemon.view(terminalId, "interactive", undefined, SIZE);
    await view.drive();
    view.type(`${argv.join(" ")}\r`);
    await this.started(terminal);
    view.close();
    if (mode === "idle") this.idle.push(name);
    return name;
  }

  /** Waits for a worker's start record, and keeps its pid and start. */
  private async started(terminal: Terminal): Promise<void> {
    const file = join(this.out, "workers", `${terminal.name}.jsonl`);
    const start = await waitFor(`${terminal.name}'s start`, 30 * SEC, () =>
      existsSync(file)
        ? readFileSync(file, "utf8")
            .split("\n")
            .map(asEvent)
            .find((e) => e?.kind === "start")
        : undefined,
    );
    if (start.kind === "start") {
      terminal.pid = start.pid;
      terminal.startedAt = start.t;
    }
  }

  private async openAgent(): Promise<void> {
    const daemon = this.live;
    const launched = await daemon.launch("soak-agent");
    this.agentId = launched.agentId;
    const agent = await this.agent("running", MIN);
    const name = this.nextName("agent");
    this.terminals.set(name, { name, load: "agent", terminalId: String(agent.terminalId) });
    this.record({ kind: "open", t: Date.now(), name, load: "agent" });
    // One real turn on the fake model, so the session has a conversation a respawn resumes: a
    // TUI asked to resume a session with none exits as soon as it starts.
    await daemon.prompt({ agentId: this.agentId, terminalId: String(agent.terminalId) }, "hello");
    await waitFor("the agent's session to be resumable", MIN, async () =>
      (await daemon.state()).agents.find((a) => a.id === this.agentId && a.resumable),
    );
  }

  /** The agent, once the daemon shows it in `state`. */
  private agent(state: string, ms: number) {
    return waitFor(`the agent ${state}`, ms, async () =>
      (await this.live.state()).agents.find((a) => a.id === this.agentId && a.state === state),
    );
  }

  /** The view kept open, a replay's; the echo timer keeps the echo shell's. */
  private async view(): Promise<void> {
    const r1 = this.terminals.get("r1");
    if (r1 === undefined) return;
    const view = await this.live.view(r1.terminalId, "observe", undefined, SIZE);
    await waitFor("r1's snapshot", 10 * SEC, () => (view.hasSnapshot() ? true : undefined), 10);
    this.viewed = [{ name: "r1", view, at: Date.now() }];
    // A second view's snapshot is the first use of r1's control connection, which then stays
    // while the kept view does. Made now, it comes before any settled count of this daemon's.
    await this.attach("r1");
  }

  /** Records what each kept view saw, and closes it. */
  private async unview(): Promise<void> {
    const viewed = this.viewed;
    this.viewed = [];
    await readArrived();
    // Each closed before any is taken apart, which would leave the rest's bytes waiting.
    const closed = viewed.map((kept) => {
      const until = Date.now();
      kept.view.close();
      return { ...kept, until };
    });
    for (const { name, view, at, until } of closed) {
      await this.recordAttach(name, view, at, until);
    }
  }

  private async recordAttach(name: string, view: View, t: number, until: number): Promise<void> {
    const snapshot = view.snapshot();
    const seen = await attachMarkers(
      name,
      snapshot,
      view.received().subarray(snapshot.length),
      SIZE,
    );
    this.record({ kind: "attach", t, until, name, ...seen });
  }

  /**
   * Attaches a view to `name`'s terminal for a few seconds, as a browser would; whether it did,
   * which it doesn't to a terminal gone, nor while the daemon is down.
   */
  private async attach(name: string): Promise<boolean> {
    const terminal = this.terminals.get(name);
    if (terminal === undefined || !this.daemonUp) return false;
    const view = await this.live.view(terminal.terminalId, "observe", undefined, SIZE);
    try {
      const { t, until, snapshot, stream } = await watch(view, this.profile.attachHoldMs);
      this.record({
        kind: "attach",
        t,
        until,
        name,
        ...(await attachMarkers(name, snapshot, stream, SIZE)),
      });
      return true;
    } finally {
      view.close();
    }
  }

  /** The churn and the samples, each on its own timer, until the window ends. */
  private async soak(): Promise<void> {
    const p = this.profile;
    const started = Date.now();
    const every = (ms: number, kind: string, lane: Lane, task: () => Promise<Outcome>) =>
      this.timers.push(setInterval(() => this.enqueue(kind, lane, task), ms));
    const { restart } = p;
    if (restart !== null)
      every(restart.everyMs, "restart", "both", () => this.restart(restart.downMs));
    every(p.rotateEveryMs, "rotate", "views", () => this.rotate());
    every(p.seamEveryMs, "seam", "views", () => this.seam());
    every(p.idleChurnEveryMs, "idle", "terminals", () => this.churnIdle());
    every(p.agentCycleEveryMs, "agent", "terminals", () => this.cycleAgent());
    every(p.settleEveryMs, "settled", "both", async () => {
      // From the wait on: what the driver does meanwhile would be counted as the processes'.
      this.settling = true;
      try {
        if (!(await this.settle())) throw new Error("not every terminal ran in 20 s");
        await this.takeSample(true);
        this.log(
          `settled; load average ${loadavg()[0]?.toFixed(1) ?? "?"}, ` +
            `${ptysInUse().used} PTYs on the machine`,
        );
      } finally {
        this.settling = false;
      }
    });
    this.timers.push(
      setInterval(
        () => void this.sample().catch((e: unknown) => this.log(`sample: ${String(e)}`)),
        p.sampleEveryMs,
      ),
    );
    if (this.faults.includes("close-holder")) {
      this.timers.push(
        setTimeout(
          () =>
            this.enqueue("fault", "both", async () => {
              const target = this.terminals.get("r2");
              if (target === undefined) return;
              this.log("fault: closing r2's holder behind the daemon's back");
              await closeHolderAt(
                join(this.live.home, "run", "holders", `${target.terminalId}.sock`),
              );
            }),
          p.warmupMs / 2,
        ),
      );
    }
    const unlessDied = (wait: Promise<unknown>) =>
      Promise.race([wait.then(() => false), this.died.promise]);
    if (await unlessDied(sleepUntil(started + p.warmupMs))) return;
    const from = Date.now();
    this.record({ kind: "window", t: from, phase: "measure" });
    const died = await unlessDied(sleep(p.measureMs));
    this.record({
      kind: "window",
      t: windowEnd(from, p.measureMs, Date.now(), died),
      phase: "end",
    });
  }

  /**
   * Waits, with the churn held, until the daemon shows every terminal of the soak's whose holder
   * still answers as running, as it does once a restart has found their holders again and the
   * agent is back; then for closed connections to go.
   */
  private async settle(): Promise<boolean> {
    const settled = await waitFor("every terminal running", 20 * SEC, async () => {
      const state = await this.live.state();
      const shown = [
        ...state.shells.map((s) => [s.id, s.state] as const),
        ...state.agents.map((a) => [String(a.terminalId), a.state] as const),
      ];
      // A terminal whose holder is gone stays lost, which is the judge's to see, not a wait's.
      const held = (id: string) => existsSync(join(this.live.home, "run", "holders", `${id}.sock`));
      const ours = shown.filter(([id]) => this.byTerminal(id) !== undefined && held(id));
      return ours.length > 0 && ours.every(([, st]) => st === "running") ? true : undefined;
    }).catch(async (error: unknown) => {
      this.log(await unsettled(error, () => this.live.state()));
      return false;
    });
    // Past the daemon's HTTP keep-alive, so no connection of the driver's is counted as its.
    if (settled) await sleep(KEEP_ALIVE_MS);
    return settled;
  }

  /**
   * Queues a churn step in its lane unless one of its kind is waiting already. Steps in a lane run
   * one by one; one in both waits for both lanes to empty, and holds both.
   */
  private enqueue(kind: string, lane: Lane, task: () => Promise<Outcome>): void {
    if (this.stopping || this.queued.has(kind)) return;
    this.queued.add(kind);
    const step = async () => {
      this.queued.delete(kind);
      if (this.stopping) return;
      const began = performance.now();
      try {
        // A step with nothing to do, an empty pool or a daemon down, did nothing to record.
        if ((await task()) !== "skipped") {
          this.record({ kind: "step", t: Date.now(), step: kind, ok: true });
        }
      } catch (error) {
        this.record({ kind: "step", t: Date.now(), step: kind, ok: false, why: String(error) });
        throw error;
      }
      const took = performance.now() - began;
      if (took > 30 * SEC) this.log(`${kind} took ${Math.round(took / SEC)} s`);
    };
    const held =
      lane === "views"
        ? this.viewsLane.hold(step)
        : lane === "terminals"
          ? this.terminalsLane.hold(step)
          : this.viewsLane.hold(() => this.terminalsLane.hold(step));
    held.catch((error: unknown) => this.log(`${kind} failed: ${String(error)}`));
  }

  private async restart(downMs: number): Promise<void> {
    const daemon = this.live;
    await this.steerEcho("paused", "pause");
    await this.unview();
    this.daemonUp = false;
    this.record({ kind: "daemon", t: Date.now(), up: false });
    await daemon.crash();
    await sleep(downMs);
    this.daemonStartedAt = Date.now();
    await daemon.restart();
    this.record({ kind: "daemon", t: Date.now(), up: true });
    this.daemonUp = true;
    await this.view();
    await this.steerEcho("resumed", `resume ${daemon.url}`);
  }

  /**
   * Tells the echo timer `command`. One that doesn't answer as it should is out of step with the
   * driver for good, so it is stopped, and its failure recorded for the judge, rather than left
   * to stop every restart after it.
   */
  private async steerEcho(answer: string, command: string): Promise<void> {
    try {
      await this.echoSays(answer, command);
    } catch (error) {
      this.record({ kind: "step", t: Date.now(), step: "echo", ok: false, why: String(error) });
      this.echo?.process.stdin.end();
      this.echo = undefined;
    }
  }

  /** The workers whose holders still answer, in a fixed order. */
  private workers(): Terminal[] {
    const home = this.live.home;
    return [...this.terminals.values()].filter(
      (t) =>
        t.load !== "agent" &&
        t.closing !== true &&
        existsSync(join(home, "run", "holders", `${t.terminalId}.sock`)),
    );
  }

  private async rotate(): Promise<Outcome> {
    const workers = this.workers();
    const next = workers[this.rotation++ % Math.max(1, workers.length)];
    if (next === undefined) return "skipped";
    try {
      return (await this.attach(next.name)) ? "done" : "skipped";
    } catch (error) {
      return closedUnder(next, error);
    }
  }

  /** Closes the oldest idle shell, checked last, and opens another, checked first. */
  private async churnIdle(): Promise<Outcome> {
    const name = this.idle.shift();
    const terminal = name === undefined ? undefined : this.terminals.get(name);
    if (name === undefined || terminal === undefined) return "skipped";
    await this.attach(name);
    terminal.closing = true;
    this.record({ kind: "close", t: Date.now(), name });
    const closedAt = Date.now();
    try {
      const closed = await this.live.request(`/v1/shells/${terminal.terminalId}/close`, {
        method: "POST",
        body: { idempotencyKey: `soak-close-${name}`, generation: 0, confirmBusy: true },
      });
      if (closed.status !== 200) {
        throw new Error(`closing ${name}: ${closed.status} ${JSON.stringify(closed.body)}`);
      }
      const opened = await this.openWorker("idle");
      await sleep(2 * SEC);
      await this.attach(opened);
    } finally {
      // The closed terminal's processes have had seconds to go; one still here outlived the
      // close, and may hold its PTY open.
      await sleepUntil(closedAt + ORPHAN_AFTER_MS);
      for (const pid of outliving(terminal, isAlive)) {
        this.record({ kind: "orphan", t: Date.now(), name, pid });
      }
      this.terminals.delete(name);
    }
  }

  /** Makes the agent exit, then respawns it, as a person restarting it would. */
  private async cycleAgent(): Promise<void> {
    const daemon = this.live;
    const running = await this.agent("running", 30 * SEC);
    const command = async (verb: string, body: Record<string, unknown>) => {
      const answered = await daemon.request(`/v1/agents/${this.agentId}/${verb}`, {
        method: "POST",
        body: {
          idempotencyKey: `soak-${verb}-${Date.now()}`,
          generation: running.generation,
          ...body,
        },
      });
      if (answered.status !== 200) {
        this.log(`agent ${verb}: ${answered.status} ${JSON.stringify(answered.body)}`);
      }
    };
    await command("signal", { signal: "SIGTERM" });
    const exited = await this.agent("exited", 30 * SEC).catch(async () => {
      this.log("the agent didn't exit on SIGTERM in 30 s; sending SIGKILL");
      await command("signal", { signal: "SIGKILL" });
      return this.agent("exited", 30 * SEC);
    });
    if (!exited.resumable || !exited.commands.includes("respawn")) {
      this.log(`the agent can't be respawned: ${JSON.stringify(exited)}`);
    }
    await command("respawn", {});
    const again = await this.agent("running", MIN);
    this.log(`the agent exited and ran again, at generation ${again.generation}`);
    const a1 = [...this.terminals.values()].find((t) => t.load === "agent");
    if (a1 !== undefined && String(again.terminalId) !== a1.terminalId) {
      this.log(`the agent's terminal moved from ${a1.terminalId} to ${String(again.terminalId)}`);
      a1.terminalId = String(again.terminalId);
    }
  }

  /**
   * A viewer's screen against the holder's own at the same offset: the holder's snapshot, a view
   * opened through the daemon, and the holder's snapshot again, kept only when no output came
   * between. Output pauses often, between a replay's turns, between a flood's bursts and between
   * an idle shell's markers, but not always, so a step tries a few terminals, a few times each.
   */
  private async seam(): Promise<Outcome> {
    const workers = this.workers();
    if (workers.length === 0 || !this.daemonUp) return "skipped";
    // One terminal of each kind of output, in turn within each, so no step tries only replays.
    for (const group of SEAM_GROUPS) {
      const kind = workers.filter((w) => group.includes(w.load));
      const turn = this.seamTurns.get(group) ?? 0;
      this.seamTurns.set(group, turn + 1);
      const target = kind[turn % Math.max(1, kind.length)];
      if (target === undefined || !this.daemonUp) continue;
      const seamed = await this.seamOn(target).catch((error: unknown) =>
        closedUnder(target, error),
      );
      if (seamed === "skipped") continue;
      if (seamed) return "done";
      this.record({ kind: "unpaused", t: Date.now(), name: target.name });
    }
    return "done";
  }

  /** One terminal's seam, if its output pauses in time: whether one was recorded. */
  private async seamOn(target: Terminal): Promise<boolean> {
    const socket = join(this.live.home, "run", "holders", `${target.terminalId}.sock`);
    return this.holders.hold(async () => {
      const client = await connectHolder(socket, { onEvent: () => {}, signal: timeout() });
      try {
        const size = client.hello.size;
        for (let attempt = 0; attempt < SEAM_ATTEMPTS; attempt++) {
          const first = await client.snapshot({ signal: timeout() });
          const view = await this.live.view(target.terminalId, "observe", undefined, size);
          try {
            await waitFor("the seam's snapshot", 10 * SEC, () =>
              view.hasSnapshot() ? true : undefined,
            );
            await sleep(300);
            const second = await client.snapshot({ signal: timeout() });
            if (first.offset !== second.offset || first.generation !== second.generation) continue;
            const equal =
              (await screenOf(view.received(), size)) === (await screenOf(first.bytes, size));
            this.record({ kind: "seam", t: Date.now(), name: target.name, equal });
            return true;
          } finally {
            view.close();
          }
        }
        return false;
      } finally {
        client.end();
      }
    });
  }

  /** A regular sample, unless a settled one is being taken, whose counts it would disturb. */
  private async sample(): Promise<void> {
    if (!this.settling) await this.takeSample(false);
  }

  /** Every holder over its own protocol, then the daemon, its terminals, and the machine's PTYs. */
  private async takeSample(settled: boolean): Promise<void> {
    const home = this.live.home;
    const daemonPid = this.daemonUp ? this.daemon?.pid : undefined;
    const read = await this.holders.hold(async () => {
      // Before the listing: the judge takes a terminal opened before `listed` as one this sample
      // could see, holder and daemon state both.
      const listed = Date.now();
      const answered: {
        terminal: Terminal;
        pid: number;
        stats: { engineBytes: number; rss: number | null; engineResets?: number | undefined };
      }[] = [];
      for (const socket of holderSockets(home)) {
        const terminal = this.byTerminal(basename(socket, ".sock"));
        if (terminal === undefined) continue;
        try {
          const client = await connectHolder(socket, { onEvent: () => {}, signal: timeout() });
          try {
            const stats = await client.stats({ signal: timeout() });
            terminal.childPid = client.hello.childPid;
            terminal.holderPid = client.hello.holderPid;
            answered.push({ terminal, pid: client.hello.holderPid, stats });
          } finally {
            client.end();
            await client.closed;
          }
        } catch {
          // A holder gone between the listing and the connection is missing from this sample.
        }
      }
      // Its hang-ups taken, so no fd counted is this sample's own.
      await sleep(settled ? SEC : 500);
      const pids = [...answered.map((a) => a.pid), ...(daemonPid === undefined ? [] : [daemonPid])];
      const parents = settled && daemonPid !== undefined ? [daemonPid] : [];
      const fds = await leastFds(pids, settled ? SETTLED_READS : 1, { parents });
      const fdReads = (pid: number) => {
        const reads = fds.get(pid)?.reads;
        return settled && reads !== undefined ? { fdReads: reads } : {};
      };
      return {
        listed,
        daemonFds: daemonPid === undefined ? null : (fds.get(daemonPid)?.fds ?? null),
        daemonFdReads: daemonPid === undefined ? {} : fdReads(daemonPid),
        daemonPidfds: daemonPid === undefined ? {} : pidfdsOf(fds.get(daemonPid)),
        daemonKinds: daemonPid === undefined ? {} : fdKindsOf(fds.get(daemonPid), hostNames(home)),
        // The soak's own: the machine's count, a kernel-wide one, counts every container's too.
        ptys: [...fds.values()].reduce((sum, use) => sum + use.ptys, 0),
        holders: answered.map(({ terminal, pid, stats }): HolderSample => ({
          name: terminal.name,
          pid,
          load: terminal.load,
          rss: stats.rss ?? processUse(pid).rss,
          fds: fds.get(pid)?.fds ?? null,
          ...fdReads(pid),
          engineBytes: stats.engineBytes,
          engineResets: stats.engineResets ?? 0,
        })),
      };
    });
    const pid = daemonPid;
    let terminals: TerminalSample[] = [];
    let daemon: DaemonSample | null = null;
    if (pid !== undefined) {
      try {
        const state = await this.live.state();
        const shown = [
          ...state.shells.map((s) => [s.id, s.state] as const),
          ...state.agents.map((a) => [String(a.terminalId), a.state] as const),
        ];
        terminals = shown.flatMap(([id, shownState]) => {
          const terminal = this.byTerminal(id);
          return terminal === undefined
            ? []
            : [{ name: terminal.name, load: terminal.load, state: shownState }];
        });
        const rss = processUse(pid).rss;
        if (rss !== null && read.daemonFds !== null) {
          daemon = {
            pid,
            rss,
            fds: read.daemonFds,
            ...read.daemonFdReads,
            ...read.daemonPidfds,
            ...read.daemonKinds,
            ageMs: Date.now() - this.daemonStartedAt,
          };
        }
      } catch (error) {
        this.log(`the daemon didn't answer a sample: ${String(error)}`);
        terminals = [];
      }
    }
    this.record({
      kind: "sample",
      t: Date.now(),
      listed: read.listed,
      settled: settled && daemon !== null,
      daemon,
      holders: read.holders,
      terminals: daemon === null ? [] : terminals,
      ptys: read.ptys,
    });
    this.panics(home);
  }

  /** Panic lines new in each holder's log since the last look. */
  private panics(home: string): void {
    for (const terminal of this.terminals.values()) {
      const file = join(home, "run", "holders", `${terminal.terminalId}.log`);
      if (!existsSync(file)) continue;
      const size = statSync(file).size;
      const from = (this.logOffsets.get(file) ?? 0) > size ? 0 : (this.logOffsets.get(file) ?? 0);
      this.logOffsets.set(file, size);
      if (size === from) continue;
      const bytes = Buffer.alloc(size - from);
      const fd = openSync(file, "r");
      try {
        readSync(fd, bytes, 0, bytes.length, from);
      } finally {
        closeSync(fd);
      }
      for (const line of bytes.toString("utf8").split("\n")) {
        if (line.includes("panicked")) {
          this.record({
            kind: "panic",
            t: Date.now(),
            name: terminal.name,
            line: line.slice(0, 500),
          });
        }
      }
    }
  }

  /**
   * Appends the daemon's lines to the run's directory as they come, so neither a restart nor a run
   * killed before its teardown loses them. A write that fails is logged once, and the rest dropped:
   * the log can't end a run.
   */
  private keepDaemonLog(text: string): void {
    if (this.daemonLogFailed) return;
    try {
      appendFileSync(join(this.out, "daemon.log"), text);
    } catch (error) {
      this.daemonLogFailed = true;
      this.log(`keeping the daemon's log: ${String(error)}`);
    }
  }

  /** Copies the holders' logs into the run's directory: stopping the daemon deletes its home. */
  private keepHolderLogs(): void {
    const holders =
      this.daemon === undefined ? undefined : join(this.daemon.home, "run", "holders");
    try {
      if (holders === undefined || !existsSync(holders)) return;
      const kept = join(this.out, "holder-logs");
      mkdirSync(kept, { recursive: true });
      for (const file of readdirSync(holders).filter((f) => /\.log(\.1)?$/.test(f))) {
        // One that can't be copied, gone or unreadable, costs its lines, never the teardown.
        try {
          copyFileSync(join(holders, file), join(kept, file));
        } catch (error) {
          this.log(`keeping ${file}: ${String(error)}`);
        }
      }
    } catch (error) {
      this.log(`keeping the holders' logs: ${String(error)}`);
    }
  }

  /** Stops the churn and closes every terminal, each close recorded first. */
  private async end(): Promise<void> {
    this.stopping = true;
    for (const timer of this.timers) clearInterval(timer);
    await this.viewsLane.hold(() => this.terminalsLane.hold(async () => {}));
    this.echo?.process.stdin.end();
    if (this.daemonUp) {
      // The kept views first: closed after the final attaches, they would close while those are
      // taken apart, their newest bytes unread.
      await this.unview().catch((e: unknown) => this.log(`unview: ${String(e)}`));
      // Each worker checked once more, so loss after its last rotating attach is seen too.
      const workers = this.workers();
      for (let i = 0; i < workers.length; i += FINAL_ATTACHES_AT_ONCE) {
        await Promise.all(
          workers
            .slice(i, i + FINAL_ATTACHES_AT_ONCE)
            .map((w) =>
              this.attach(w.name).catch((e: unknown) => this.log(`final attach: ${String(e)}`)),
            ),
        );
      }
    }
    for (const name of this.terminals.keys()) this.record({ kind: "close", t: Date.now(), name });
    this.keepHolderLogs();
    this.stoppingDaemon = true;
    await this.daemon?.stop().catch((e: unknown) => this.log(`stopping the daemon: ${String(e)}`));
    await this.model?.close();
  }
}

/** `make soak`: a run, refused off a disposable host, or a run's directory judged again. */
export async function main(
  args: readonly string[],
  sandboxed = inSignalSandbox(),
): Promise<number> {
  const parsed = parseSoakArgs(args);
  if ("judge" in parsed) {
    const saved: unknown = JSON.parse(readFileSync(join(parsed.judge, "profile.json"), "utf8"));
    const named = typeof saved === "object" && saved !== null && "name" in saved ? saved.name : "";
    const hours = typeof saved === "object" && saved !== null && "hours" in saved ? saved.hours : 0;
    if (!isProfile(named) || typeof hours !== "number") {
      throw new Error(`${parsed.judge}/profile.json names no profile`);
    }
    const verdict = judge(await readRun(parsed.judge), profile(named, hours).judge);
    console.log(report(verdict));
    return verdict.pass ? 0 : 1;
  }
  // Before anything is made: a run's holders signal every process in their sessions.
  requireSignalSandbox(sandboxed);
  console.log(
    `soak: ${parsed.profile.name}, ${parsed.profile.hours} h measured, into ${parsed.out}`,
  );
  return new Soak(parsed.profile, parsed.out, parsed.faults).run();
}

// Exits outright: a handle left open by a view or a holder connection can't keep the run alive.
if (isMain(import.meta)) process.exit(await main(process.argv.slice(2)));
