// What a soak run records, one JSON line each (scripts/soak.ts, scripts/soak-worker.ts), and
// which the soak judge (crates/bazhen-soak) reads back.
//
// What the driver must hold to for the judge to be sound: a terminal's name is never reused, its
// `open` is recorded once the daemon has made it, and its `close` before the close is asked
// for, so nothing the close causes predates it.

import type { Mode } from "./soak-worker.ts";

/** What a terminal runs: a worker's mode, or a real agent. */
export type Load = Mode | "agent";

export interface DaemonSample {
  readonly pid: number;
  readonly rss: number;
  readonly fds: number;
  /** A settled sample's fd count at each of its reads, in order: `fds` is the least of them. */
  readonly fdReads?: readonly number[];
  /** Of the settled `fds`, how many are pidfds, read with them, where the OS names them. */
  readonly pidfds?: number;
  /**
   * The pids of its live children, unreaped ones included, at the read `fds` is from; none where
   * a child came or went during every read.
   */
  readonly children?: readonly number[];
  /**
   * Its fds by kind at the read `fds` is from: paths have the host's names taken out, and a unix
   * socket names the process at its other end. Evidence, but for its database's: counts reads
   * those, for the fds `SQLite` holds for connections already closed.
   */
  readonly fdKinds?: Readonly<Record<string, number>>;
  /** Why no process could be named at the other end of its unix sockets, where none could. */
  readonly peersUnknown?: string;
  /** How long this daemon process has run. */
  readonly ageMs: number;
}

export interface HolderSample {
  readonly name: string;
  readonly pid: number;
  readonly load: Load;
  /** Null where the OS won't say. */
  readonly rss: number | null;
  readonly fds: number | null;
  /** A settled sample's fd count at each of its reads, in order: `fds` is the least of them. */
  readonly fdReads?: readonly number[];
  readonly engineBytes: number;
  readonly engineResets: number;
}

/** A terminal as `/v1/state` shows it. */
export interface TerminalSample {
  readonly name: string;
  readonly load: Load;
  readonly state: string;
}

/** Consecutive marker numbers, from the first to the last. */
export type MarkerRun = readonly [first: number, last: number];

export type SoakEvent =
  /** Warm-up ends at `measure`; the run at `end`. */
  | { readonly kind: "window"; readonly t: number; readonly phase: "measure" | "end" }
  /**
   * The daemon has made a terminal: from here on it has a holder, a state and, unless it runs an
   * agent, a worker.
   */
  | { readonly kind: "open"; readonly t: number; readonly name: string; readonly load: Load }
  | {
      readonly kind: "sample";
      readonly t: number;
      /**
       * When its readings began: the holders' listing, then the daemon's state. A terminal opened
       * after this may be missing from both, though opened before `t`.
       */
      readonly listed: number;
      /** Taken with the churn held, every churned thing settled: counts must be at baseline. */
      readonly settled: boolean;
      /** Null while the daemon is down. */
      readonly daemon: DaemonSample | null;
      /** Every holder alive, whether or not the daemon is up. */
      readonly holders: readonly HolderSample[];
      /** Every terminal the daemon shows; empty while it is down. */
      readonly terminals: readonly TerminalSample[];
      /**
       * PTY masters the soak's holders and daemon hold. Not the machine's count, which is the
       * kernel's across every container on it: a test container's would move with the host's
       * terminals. A master some other process held would go uncounted; the children of a
       * closed terminal, which hold its other end, are checked as orphans instead.
       */
      readonly ptys: number;
    }
  /** The driver is about to close a terminal: its holder and program may end from here on. */
  | { readonly kind: "close"; readonly t: number; readonly name: string }
  /** The daemon went down or came back up; `why` says why a daemon no one killed went down. */
  | { readonly kind: "daemon"; readonly t: number; readonly up: boolean; readonly why?: string }
  /**
   * The marker numbers one attach saw, in its snapshot and then in its stream, as runs: `t` when
   * its snapshot had arrived, `until` when its stream was last read, which for a view kept open a
   * whole daemon life is that life's end.
   */
  | {
      readonly kind: "attach";
      readonly t: number;
      readonly until: number;
      readonly name: string;
      readonly snapshot: readonly MarkerRun[];
      readonly stream: readonly MarkerRun[];
    }
  /** A seam tried on a terminal whose output never paused long enough to compare. */
  | { readonly kind: "unpaused"; readonly t: number; readonly name: string }
  /** A viewer's screen compared cell by cell with the holder's own at the same offset. */
  | { readonly kind: "seam"; readonly t: number; readonly name: string; readonly equal: boolean }
  /** A keystroke typed through a view, until its echo came back; null if it never did. */
  | {
      readonly kind: "echo";
      readonly t: number;
      readonly ms: number | null;
      readonly flooding: boolean;
    }
  /** A program still running after its holder closed. */
  | { readonly kind: "orphan"; readonly t: number; readonly name: string; readonly pid: number }
  | { readonly kind: "panic"; readonly t: number; readonly name: string; readonly line: string }
  | { readonly kind: "start"; readonly t: number; readonly name: string; readonly pid: number }
  | {
      readonly kind: "probe";
      readonly t: number;
      readonly name: string;
      readonly ms: number | null;
    }
  /** Every marker up to `n` has been written to the terminal, as its worker records. */
  | { readonly kind: "marker"; readonly t: number; readonly name: string; readonly n: number }
  /**
   * A churn step the driver took, or tried to: a restart, an agent cycle, an idle shell replaced,
   * an attach, a seam, a settled sample. One that failed says why.
   */
  | {
      readonly kind: "step";
      readonly t: number;
      readonly step: string;
      readonly ok: boolean;
      readonly why?: string;
    }
  | { readonly kind: "hup"; readonly t: number; readonly name: string }
  | { readonly kind: "exit"; readonly t: number; readonly name: string; readonly why: string };
