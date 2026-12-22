import type { TerminalState } from "@bazhen/protocol/web";
import type { LampState } from "@bazhen/web-ui/tone.ts";

/** What of a shell its standing is read from. Times are the protocol's timestamps. */
export type ShellFacts = {
  state: TerminalState;
  /** Whether a program runs in its foreground. */
  busy: boolean;
  /** When it began opening, while it is still being opened. */
  creatingSince?: string | null | undefined;
  /** When it was opened, which its wait is counted from when `creatingSince` can't be read. */
  openedAt: string | null;
  /** Whether it ever had a terminal. Null when the daemon doesn't say. */
  started: boolean | null;
  /** Whether Bazhen gave up opening it, rather than anyone closing it. */
  givenUp: boolean;
  /** Whether it runs on a holder this Bazhen can't fully serve. */
  needsRestart: boolean;
  /** Whether a restart can type its last command back. */
  retypeable: boolean;
};

/** Something the person can do about a shell that isn't running. */
export type ShellOffer = "force-close" | "try-again" | "dismiss" | "restart" | "restart-and-type";

/** The words on each offer's button. */
export const OFFER_LABELS: Readonly<Record<ShellOffer, string>> = {
  "force-close": "Force close",
  "try-again": "Try again",
  dismiss: "Dismiss",
  restart: "Restart",
  "restart-and-type": "Restart and type its last command",
};

/** What a shell's standing comes from: more than its lamp says where a strip explains it. */
export type StandingKind =
  | "running"
  | "idle"
  | "starting"
  | "not-answering"
  | "closing"
  | "gave-up"
  | "close-unanswered"
  | "failed"
  | "lost"
  | "needs-restart"
  | "exited"
  | "closed"
  | "unknown";

/** How a shell stands: its lamp, the lamp's word, and, when something is wrong, what and what to do. */
export type Standing = {
  kind: StandingKind;
  lamp: LampState;
  word: string;
  notice: string | null;
  offers: readonly ShellOffer[];
};

/** How long a shell may take to start before it is said not to answer. */
export const ANSWERS_WITHIN_MS = 10_000;

/** How long a close sent from this page may take before the shell is said not to answer it. */
export const CLOSES_WITHIN_MS = 5_000;

const quiet = (kind: StandingKind, lamp: LampState, word: string = kind): Standing => ({
  kind,
  lamp,
  word,
  notice: null,
  offers: [],
});

const CLOSING = quiet("closing", "closing");

const failed = (kind: StandingKind, notice: string): Standing => ({
  kind,
  lamp: "failed-to-start",
  word: "failed to start",
  notice,
  offers: ["try-again", "dismiss"],
});

/** `at` in milliseconds, or nothing for a time it can't read. */
function read(at: string | null | undefined): number | undefined {
  const time = Date.parse(at ?? "");
  return Number.isNaN(time) ? undefined : time;
}

/** A shell with no time to count from may have waited for ever, so it isn't said to be starting. */
function opening(shell: ShellFacts, now: number): Standing {
  const from = read(shell.creatingSince) ?? read(shell.openedAt);
  const waited = from === undefined ? undefined : now - from;
  if (waited !== undefined && waited < ANSWERS_WITHIN_MS) return quiet("starting", "starting");
  const time = waited === undefined ? "" : ` for ${Math.floor(waited / 1000)}s`;
  return {
    kind: "not-answering",
    lamp: "not-answering",
    word: "not answering",
    notice: `Not answering${time}. Holds a start slot.`,
    offers: ["force-close"],
  };
}

function closing(shell: ShellFacts, closedAt: number | undefined, now: number): Standing {
  if (shell.givenUp) return failed("gave-up", "Failed to start: Bazhen gave up opening it.");
  if (shell.started !== false) return CLOSING;
  if (closedAt !== undefined && now - closedAt < CLOSES_WITHIN_MS) return CLOSING;
  return failed("close-unanswered", "Closed, but not answering. Dismiss closes it by force.");
}

/**
 * A shell its holder still runs, but not in full here. It offers no restart, which the daemon
 * takes only of a lost shell; what to do depends on its holder, which the open shell tells.
 */
const NEEDS_RESTART: Standing = {
  kind: "needs-restart",
  lamp: "failing",
  word: "needs a restart",
  notice: "Runs on a holder this Bazhen can't fully serve. Open it to see what to do.",
  offers: [],
};

/**
 * How `shell` stands at `now`. `closedAt` is when this page sent its close, if it did: a shell that
 * never started has nothing to end, so one still closing after that isn't answering.
 */
export function shellStanding(shell: ShellFacts, now: number, closedAt?: number): Standing {
  switch (shell.state) {
    case "running":
      if (shell.needsRestart) return NEEDS_RESTART;
      return shell.busy ? quiet("running", "working") : quiet("idle", "idle");
    case "creating":
      return opening(shell, now);
    case "closing":
      return closing(shell, closedAt, now);
    case "failed":
      return failed("failed", "Failed to start.");
    case "lost":
      return {
        kind: "lost",
        lamp: "lost",
        word: "lost",
        notice: "Lost its terminal.",
        offers: [shell.retypeable ? "restart-and-type" : "restart", "dismiss"],
      };
    case "unknown":
      return quiet("unknown", "not-answering");
    case "exited":
      return shell.needsRestart ? NEEDS_RESTART : quiet("exited", "idle");
    case "closed":
      break;
  }
  return quiet("closed", "idle");
}
