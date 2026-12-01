// The one way a holder test starts a process: in the run's HOME, with an environment
// ./holder-home.ts checks, so nothing it starts can reach the user's tmux servers or files.
// tests/holder may not import child_process itself (scripts/lint-config.ts); the
// helper that spawns a real holder belongs here too, passing its spec's env the same way.

import { spawnSync, type SpawnSyncReturns } from "node:child_process";
import { once } from "node:events";
import { existsSync, readFileSync, rmSync } from "node:fs";
import { createInterface } from "node:readline";
import { fileURLToPath } from "node:url";
import {
  type Containment,
  HolderStartFailed,
  holderSocket as socketUnder,
  holderSocketRefusal,
  inSignalSandbox,
  killHolder,
  readProcess,
  signalGroup,
  spawnGroup,
  startHolder,
  type StartHolderOptions,
  type TerminalCaps,
  terminalScope,
  vouchHolder,
} from "@bazhen/host-guard";
import { HOLDER_PROTOCOL_VERSION, type HolderTheme } from "@bazhen/protocol/holder";
import { connectHolder, type HolderClient } from "@bazhen/runtime-holder";
import {
  holderEnv,
  holderProcessSpec,
  holderSocket,
  requireHolderEnv,
  runDir,
  type TerminalSpec,
  testHome,
  userDir,
} from "./holder-home.ts";
import { requireSignalSandbox } from "./disposable-host.ts";
import { record } from "./holder-ledger.ts";

/** Runs `argv` to its end in the run's HOME, with `env`, which `requireHolderEnv` must pass. */
export function runInHome(
  argv: readonly [string, ...string[]],
  env: Readonly<Record<string, string>> = holderEnv(),
): SpawnSyncReturns<string> {
  const [file, ...args] = argv;
  return spawnSync(file, args, {
    env: requireHolderEnv(env),
    cwd: userDir(testHome()),
    encoding: "utf8",
  });
}

/** The pid of a process that has exited and been reaped, as a closed holder's is. */
export const exitedPid = (): number => runInHome(["true"]).pid;

/** The binaries `make test-holder` builds first (`build-holder`). */
export const HOLDER_BINARY = fileURLToPath(
  new URL("../../target/debug/bazhen-holder", import.meta.url),
);
/** The engine's replay bin, which feeds a recording to an engine of its own and reports its stats. */
const REPLAY_BINARY = fileURLToPath(
  new URL("../../target/debug/bazhen-holder-replay", import.meta.url),
);
/** What `bazhen-holder-replay` says of an engine it fed a recording. */
export interface EngineReport {
  readonly engineBytes: number;
  readonly historyBytes: number;
  readonly historyRows: number;
}

function isEngineReport(parsed: unknown): parsed is EngineReport {
  return (
    typeof parsed === "object" &&
    parsed !== null &&
    "engineBytes" in parsed &&
    typeof parsed.engineBytes === "number" &&
    "historyBytes" in parsed &&
    typeof parsed.historyBytes === "number" &&
    "historyRows" in parsed &&
    typeof parsed.historyRows === "number"
  );
}

/**
 * Feeds `recording` to an engine of the replay bin's own, of `size` keeping `historyLines` rows,
 * and returns its stats: what a holder's engine fed the same bytes must report.
 */
export function replayEngine(
  recording: string,
  size: { readonly cols: number; readonly rows: number },
  historyLines: number,
): EngineReport {
  const args = [String(size.cols), String(size.rows), String(historyLines), "1", recording];
  const run = spawnSync(REPLAY_BINARY, args, { input: "", encoding: "utf8" });
  if (run.status !== 0) throw new Error(`the replay bin failed: ${run.stderr || run.error}`);
  const parsed: unknown = JSON.parse(run.stdout);
  if (!isEngineReport(parsed)) throw new Error(`the replay bin said ${run.stdout}`);
  return parsed;
}

/**
 * CPU-seconds a holder may use: one that spins, under a mutant say, dies of SIGXCPU instead. A
 * holder reads its child's output as fast as it comes, so one that floods spends its CPU at the
 * child's pace; a test that floods for longer gives its holders more.
 */
const CPU_SECONDS = 10;
const CLOSE_MS = 5_000;

export interface SpawnedHolder {
  readonly terminalId: string;
  readonly socket: string;
  readonly pid: number;
  /** When it started, as `ps` said before it read its spec. */
  readonly start: number;
  /** Its exit code, once it has exited; null for a signal. */
  readonly exited: Promise<number | null>;
  /** Its ledger entry, which `closeHolder` removes. */
  readonly entry: string;
}

/**
 * Starts a holder through host-guard's `startHolder`, from the run's HOME, under the CPU limit,
 * recorded in the ledger before it reads its spec, so a run that dies before closing it has it
 * swept by the next.
 */
async function startRecorded(
  options: StartHolderOptions,
  cpuLimit = CPU_SECONDS,
): Promise<SpawnedHolder> {
  const { terminalId, socket } = options.spec;
  let entry: string | undefined;
  try {
    const started = await startHolder({
      ...options,
      cwd: userDir(testHome()),
      limits: { cpuSeconds: cpuLimit },
      onStarted: async ({ pid, start }) => {
        entry = await record(pid, start, socket);
      },
    });
    const { pid, start, exited } = started;
    return { terminalId, socket, pid, start, exited, entry: entry! };
  } catch (error) {
    // One left running stays recorded, for the next run's sweep to kill.
    const running = error instanceof HolderStartFailed && error.running;
    if (entry !== undefined && !running) rmSync(entry, { force: true });
    throw error;
  }
}

/**
 * Starts a holder for `terminalId` running `argv`, as the daemon does, and waits for `ready`. Its
 * socket is the run's, and its child's env what `holderEnv()` builds.
 */
export async function spawnHolder(
  terminalId: string,
  argv: readonly [string, ...string[]],
  {
    theme,
    sandboxed = inSignalSandbox(),
    bareHolder = false,
    binary = HOLDER_BINARY,
    containment,
  }: {
    readonly theme?: HolderTheme;
    readonly sandboxed?: boolean;
    /** The holder binary, by absolute path: the one Cargo built, unless installed elsewhere. */
    readonly binary?: string;
    /** Start the holder itself with no environment at all, as the daemon does. */
    readonly bareHolder?: boolean;
    /** Start it in a scope of its own, as the daemon does when terminals can be contained. */
    readonly containment?: Containment;
  } = {},
): Promise<SpawnedHolder> {
  requireSignalSandbox(sandboxed);
  const socket = holderSocket(terminalId);
  const spec = {
    protocol: [HOLDER_PROTOCOL_VERSION],
    terminalId,
    socket,
    tags: {},
    size: { cols: 80, rows: 24 },
    ...holderProcessSpec(argv),
    ...(theme === undefined ? {} : { theme }),
  };
  return startRecorded({
    binary,
    root: runDir(testHome()),
    spec,
    env: bareHolder ? {} : requireHolderEnv(holderEnv()),
    ...(containment?.kind === "scoped" && { scope: terminalScope(containment, terminalId) }),
  });
}

const isEnv = (value: unknown): value is Readonly<Record<string, string>> =>
  typeof value === "object" &&
  value !== null &&
  Object.values(value).every((entry) => typeof entry === "string");

/**
 * A `start` for a `HolderRuntime` under test: each holder it starts is started as `spawnHolder`
 * starts one, its child's env checked as every holder test's is, and collected in `started` for
 * `closeHolder` to end, each allowed `cpuLimit` seconds of CPU.
 */
export function holderStarter(
  started: SpawnedHolder[],
  sandboxed = inSignalSandbox(),
  cpuLimit = CPU_SECONDS,
) {
  return async (options: StartHolderOptions): Promise<SpawnedHolder> => {
    requireSignalSandbox(sandboxed);
    const env = "env" in options.spec ? options.spec.env : undefined;
    if (!isEnv(env)) throw new Error("a holder test's spawn spec carries no environment");
    requireHolderEnv(env);
    const holder = await startRecorded(options, cpuLimit);
    started.push(holder);
    return holder;
  };
}

/**
 * A terminal a holder test started, as the daemon records one and the stand-in daemon reads it:
 * its id, and the locator of its holder, each field a string.
 */
export interface HolderTerminal {
  readonly terminalId: string;
  readonly locator: Readonly<Record<string, string>>;
}

/** How long a holder just started has to answer `hello`, as the daemon's runtime gives it. */
const HELLO_MS = 2_000;
/** What a terminal's COLORTERM is unless its own variables say. */
const DEFAULT_COLORTERM = "truecolor";

/**
 * The socket the holder for `terminalId` binds under the run root `root`, refusing one no holder
 * may bind, as the daemon's runtime places it.
 */
function socketOf(root: string, terminalId: string): string {
  const socket = socketUnder(root, terminalId);
  const refused = holderSocketRefusal(socket, root, terminalId);
  if (refused !== undefined) throw new RangeError(`terminal ${terminalId}: ${refused}`);
  return socket;
}

/** A shell's tags as a holder keeps them: its kind, with no agent linked. */
const encodeTags = (tags: TerminalSpec["tags"]) => ({ kind: tags.kind });

/**
 * Starts `spec`'s terminal under the run root `root`, as the daemon's runtime creates one, through
 * `holderStarter`: recorded in the ledger, under `cpuLimit`, its child's env checked, and collected
 * in `started`. Returns it once its holder says hello as that terminal's; one that doesn't is
 * ended, and the start throws.
 */
export async function startTerminal(
  root: string,
  spec: TerminalSpec,
  started: SpawnedHolder[],
  cpuLimit = CPU_SECONDS,
): Promise<HolderTerminal> {
  const { terminalId } = spec;
  const socket = socketOf(root, terminalId);
  const holderSpec = {
    protocol: [HOLDER_PROTOCOL_VERSION],
    terminalId,
    socket,
    tags: encodeTags(spec.tags),
    size: spec.size,
    historyLines: spec.historyLines,
    argv: [...spec.argv],
    cwd: spec.cwd,
    env: {
      ...holderEnv(),
      ...spec.env,
      TERM: "xterm-256color",
      COLORTERM: spec.env["COLORTERM"] ?? DEFAULT_COLORTERM,
    },
    generation: spec.generation,
  };
  const start = holderStarter(started, undefined, cpuLimit);
  const holder = await start({ binary: HOLDER_BINARY, root, spec: holderSpec, env: {} });
  let client: HolderClient | undefined;
  try {
    client = await connectHolder(socket, {
      onEvent: () => {},
      signal: AbortSignal.timeout(HELLO_MS),
    });
  } catch (error) {
    await killTestHolder(holder);
    throw new Error(`terminal ${terminalId}: its holder started but doesn't answer`, {
      cause: error,
    });
  }
  const { hello } = client;
  client.end();
  if (hello.terminalId !== terminalId) {
    await killTestHolder(holder);
    throw new Error(`terminal ${terminalId}: ${hello.terminalId}'s holder answers at its socket`);
  }
  return {
    terminalId,
    locator: {
      socket,
      holderPid: String(hello.holderPid),
      holderStart: String(hello.holderStart),
      childPid: String(hello.childPid),
      childStart: String(hello.childStart),
      generation: String(hello.generation),
    },
  };
}

/**
 * Kills a holder a test started, as a reboot would, once `ps` shows it is still that holder, and
 * waits for it to exit; its ledger entry goes with it.
 */
export async function killTestHolder(holder: SpawnedHolder, within = CLOSE_MS): Promise<void> {
  requireSignalSandbox(inSignalSandbox());
  const proof = await vouchHolder({ pid: holder.pid, start: holder.start });
  if (proof !== null) killHolder(proof);
  const deadline = new Promise<never>((_, refuse) =>
    setTimeout(() => refuse(new Error(`holder ${holder.pid} outlived its kill`)), within).unref(),
  );
  await Promise.race([holder.exited, deadline]);
  rmSync(holder.entry, { force: true });
}

const closed = new WeakMap<SpawnedHolder, Promise<number | null>>();

/**
 * Closes a holder by the protocol and waits, for `within` ms at most, for it to hang up and exit,
 * with its exit code; one already exited just has its exit code returned. Closing one twice is
 * closing it once. Its ledger entry goes once its exit is seen; one that didn't exit stays
 * recorded, for the next run's sweep to kill.
 */
export function closeHolder(holder: SpawnedHolder, within = CLOSE_MS): Promise<number | null> {
  const already = closed.get(holder);
  if (already !== undefined) return already;
  const closing = (async () => {
    const before = await exitedAlready(holder);
    if (before !== null) {
      forget(holder);
      return before.code;
    }
    const signal = AbortSignal.timeout(within);
    const deadline = new Promise<never>((_, refuse) =>
      signal.addEventListener("abort", () => refuse(signal.reason)),
    );
    // Its refusal matters only where it is raced, below; one that never is goes unhandled.
    deadline.catch(() => {});
    let client: HolderClient | undefined;
    try {
      client = await connectHolder(holder.socket, { onEvent: () => {}, signal });
      await client.close({ signal });
      await Promise.race([client.ended, deadline]);
      const code = await Promise.race([holder.exited, deadline]);
      forget(holder);
      return code;
    } catch (error) {
      if (!signal.aborted) throw error;
      throw new Error(`the holder ${holder.pid} didn't close within ${within} ms`, {
        cause: error,
      });
    } finally {
      client?.end();
    }
  })();
  closed.set(holder, closing);
  return closing;
}

/** Its exit code if it has already exited, without waiting for it: null if it hasn't. */
const exitedAlready = (holder: SpawnedHolder) =>
  Promise.race([
    holder.exited.then((code) => ({ code })),
    // A macrotask runs after every settled promise's callbacks, so an exit seen wins.
    new Promise<null>((done) => setImmediate(() => done(null))),
  ]);

/** Forgets a holder seen to exit, so the ledger keeps no entry for it. */
function forget(holder: SpawnedHolder): void {
  rmSync(holder.entry, { force: true });
}

export { START_SKEW_S } from "@bazhen/host-guard";

/** When `pid` started, in epoch seconds, as `ps` says; null for a pid with no process. */
export async function processStart(pid: number): Promise<number | null> {
  const reading = await readProcess(pid);
  if (reading === "absent") return null;
  if (reading === "unreadable") throw new Error(`ps can't say what ${pid} is`);
  return reading.start;
}

/** The chaos tests' stand-in daemon, crates/bazhen-stand-in-daemon, which `build-holder` builds. */
const STAND_IN = fileURLToPath(
  new URL("../../target/debug/bazhen-stand-in-daemon", import.meta.url),
);

/**
 * What host-guard's own probe, which the daemon's runtime runs, finds of containment under `caps`:
 * the stand-in daemon's one line, parsed. It probes with the run's environment, as `probeSuite`
 * does, since the user manager it reaches is the runner's.
 */
export function standInContainment(caps: TerminalCaps): unknown {
  const run = spawnSync(STAND_IN, ["--containment", JSON.stringify(caps)], { encoding: "utf8" });
  if (run.status !== 0) throw new Error(`the stand-in's probe failed: ${run.stderr || run.error}`);
  return JSON.parse(run.stdout);
}

/** A stand-in daemon a chaos test started, which only this module may signal. */
export interface StandInProcess {
  /** Settles once it has exited and every line it printed has been read. */
  readonly done: Promise<void>;
  /** Kills, stops or continues its whole group, which nothing but it is in. */
  signal(signal: "SIGKILL" | "SIGSTOP" | "SIGCONT"): void;
}

/**
 * How a stand-in starts: as the daemon would, or running out of descriptors first, which it may
 * only under a cap of its own, `nofile`, so the system's file table is never what runs out.
 */
export type StandInOptions =
  | { readonly exhaust?: false }
  | { readonly exhaust: true; readonly nofile: number };

/**
 * Starts the stand-in daemon on `refs`, whose holders bind in `root`, in a group of its own, with
 * the run's environment, and hands each line it prints to `onLine`.
 */
export function startStandIn(
  root: string,
  refs: readonly HolderTerminal[],
  onLine: (line: string) => void,
  options: StandInOptions = {},
): StandInProcess {
  const standIn = [STAND_IN, root, JSON.stringify(refs)];
  const argv =
    options.exhaust === true
      ? [
          "/bin/sh",
          "-c",
          `ulimit -n ${options.nofile} && exec "$@"`,
          "stand-in",
          ...standIn,
          "--exhaust",
        ]
      : standIn;
  const { done, signal } = spawnStandIn(argv, onLine);
  return { done: done.then(() => {}), signal };
}

/**
 * Runs `argv`, a stand-in daemon's, in a group of its own, from the run's HOME with its
 * environment, handing each line it prints to `onLine`; `done` settles with its exit code once it
 * has exited and every line it printed has been read.
 */
function spawnStandIn(argv: readonly string[], onLine: (line: string) => void) {
  requireSignalSandbox(inSignalSandbox());
  const [command = STAND_IN, ...args] = argv;
  const child = spawnGroup(command, args, {
    stdio: ["ignore", "pipe", "inherit"],
    cwd: userDir(testHome()),
    env: holderEnv(),
  });
  const lines = createInterface({ input: child.stdout! });
  lines.on("line", onLine);
  const done = Promise.all([once(child, "exit"), once(lines, "close")]).then(() => child.exitCode);
  return {
    done,
    signal: (signal: Parameters<StandInProcess["signal"]>[0]) => signalGroup(child, signal),
  };
}

/** How long a stand-in asked for its health or what is gone has to answer and exit. */
const ASK_MS = 20_000;
/** The stand-ins asked something that haven't answered yet, for `endAskedStandIns` to kill. */
const asking = new Set<StandInProcess>();

/**
 * Runs the stand-in on `refs` with `flag` to its end, and returns each line it printed, parsed.
 * One still running after `ASK_MS` is killed, and the ask throws naming what it waited for.
 */
async function askStandIn(
  root: string,
  refs: readonly HolderTerminal[],
  flag: "--health" | "--gone",
): Promise<unknown[]> {
  const printed: string[] = [];
  const { done, signal } = spawnStandIn([STAND_IN, root, JSON.stringify(refs), flag], (line) =>
    printed.push(line),
  );
  const standIn: StandInProcess = { done: done.then(() => {}), signal };
  asking.add(standIn);
  let timer: NodeJS.Timeout | undefined;
  const late = new Promise<"late">((resolve) => {
    timer = setTimeout(() => resolve("late"), ASK_MS);
  });
  try {
    const code = await Promise.race([done, late]);
    if (code === "late") {
      signal("SIGKILL");
      await done;
      throw new Error(
        `the stand-in's ${flag} never answered and exited within ${ASK_MS} ms; ` +
          `it printed ${JSON.stringify(printed)}`,
      );
    }
    if (code !== 0) throw new Error(`the stand-in's ${flag} exited ${code}: ${printed.join("\n")}`);
    return printed.map((line): unknown => JSON.parse(line));
  } finally {
    clearTimeout(timer);
    asking.delete(standIn);
  }
}

/**
 * Kills each stand-in asked for its health or what is gone that hasn't answered, and waits for it
 * to exit: one a case gave up on runs on otherwise. For a file's `afterAll`.
 */
export async function endAskedStandIns(): Promise<void> {
  await Promise.all(
    [...asking].map(async (standIn) => {
      standIn.signal("SIGKILL");
      await standIn.done;
    }),
  );
}

const isHealthLine = (line: unknown): line is { readonly type: "health"; readonly state: string } =>
  typeof line === "object" &&
  line !== null &&
  "type" in line &&
  line.type === "health" &&
  "state" in line &&
  typeof line.state === "string";

const isGoneLine = (
  line: unknown,
): line is { readonly type: "gone"; readonly t: string; readonly gone: boolean } =>
  typeof line === "object" &&
  line !== null &&
  "type" in line &&
  line.type === "gone" &&
  "t" in line &&
  typeof line.t === "string" &&
  "gone" in line &&
  typeof line.gone === "boolean";

/**
 * What the daemon's holder runtime says of its health on `refs`, whose holders bind in `root`, as
 * the stand-in's `--health` prints it. The runtime tells each holder still running with its
 * socket gone to bind it again, as the daemon's health check does.
 */
export async function standInHealth(
  root: string,
  refs: readonly HolderTerminal[],
): Promise<{ readonly state: string }> {
  const said = await askStandIn(root, refs, "--health");
  const [health] = said;
  if (said.length !== 1 || !isHealthLine(health)) {
    throw new Error(`the stand-in's --health said ${JSON.stringify(said)}`);
  }
  return { state: health.state };
}

/**
 * Whether the daemon's holder runtime calls each of `refs`, whose holders bind in `root`, gone, in
 * their order, as the stand-in's `--gone` prints it.
 */
export async function standInGone(
  root: string,
  refs: readonly HolderTerminal[],
): Promise<boolean[]> {
  const said = await askStandIn(root, refs, "--gone");
  const gone = said.filter(isGoneLine);
  const told = gone.map((line) => line.t);
  const asked = refs.map((ref) => ref.terminalId);
  if (gone.length !== said.length || JSON.stringify(told) !== JSON.stringify(asked)) {
    throw new Error(`the stand-in's --gone said ${JSON.stringify(said)} of ${asked.join(", ")}`);
  }
  return gone.map((line) => line.gone);
}

// A process's /proc/<pid>/stat: its command, in parentheses that may hold anything, then fields
// from the third on, of which utime and stime are the 14th and 15th, in clock ticks.
const STAT_TAIL = /\)\s+(.*)$/s;
/** USER_HZ, which /proc counts CPU time in: 100 on the x86_64 and aarch64 Linux the suite runs on. */
const TICKS_PER_SECOND = 100;

/**
 * The CPU time `pid` has used, user and system together, in seconds; null where /proc doesn't
 * say, as on macOS.
 */
export function cpuSeconds(pid: number): number | null {
  const path = `/proc/${pid}/stat`;
  if (!existsSync(path)) return null;
  const fields = STAT_TAIL.exec(readFileSync(path, "utf8"))?.[1]?.split(" ");
  const utime = Number(fields?.[11]);
  const stime = Number(fields?.[12]);
  if (!Number.isFinite(utime) || !Number.isFinite(stime)) throw new Error(`can't read ${path}`);
  return (utime + stime) / TICKS_PER_SECOND;
}
