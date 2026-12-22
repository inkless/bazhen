import type { Shell } from "@bazhen/protocol/web";
import type { ShellFacts, StandingKind } from "./standing.ts";

/** What the open shell is drawn from. */
export type OpenShell = Omit<ShellFacts, "needsRestart"> &
  Pick<
    Shell,
    | "id"
    | "generation"
    | "theme"
    | "cwd"
    | "linkedAgentId"
    | "needsRestart"
    | "failure"
    | "givesUpAt"
  > & { label: string };

/** What the strip under an open shell's head says. */
export type ShellNoticeWords = {
  tone: "neutral" | "caution" | "danger";
  title: string;
  text: string;
  /** A command to check before following `text`, drawn as code after it. */
  command?: string;
};

const FAILED = {
  open_rejected: "Its terminal couldn't be opened.",
  daemon_restart: "Bazhen restarted while it was opening.",
} as const;

/** `ms` as a person counts it down: "1m 12s". */
function span(ms: number): string {
  const seconds = Math.ceil(ms / 1000);
  const minutes = Math.floor(seconds / 60);
  return minutes === 0 ? `${seconds}s` : `${minutes}m ${seconds % 60}s`;
}

/** When Bazhen gives up opening it, where the daemon has said and it is still to come. */
function givesUp(shell: OpenShell, now: number): string {
  const left = Date.parse(shell.givesUpAt ?? "") - now;
  return left > 0 ? ` Bazhen gives up on it in ${span(left)}.` : "";
}

/** `at` as `ps -o lstart` prints a time in UTC, its day padded with a space: "Thu Dec  3 04:05:06 2026". */
function asPsPrints(at: string | null): string | null {
  const [day, date, month, year, time] = new Date(at ?? "").toUTCString().split(/,? /);
  return time === undefined ? null : `${day} ${month} ${date?.replace(/^0/, " ")} ${time} ${year}`;
}

/**
 * The daemon restarts only a lost shell, and never ends a holder it can't speak to itself. A pid
 * can be another holder's by the time it is read, and only its start tells: the daemon records the
 * shell as opened, then starts its holder. So without that time to compare, no process is named.
 */
function onOldHolder({ needsRestart, openedAt }: OpenShell): ShellNoticeWords {
  const words = { tone: "caution", title: "Needs a restart." } as const;
  if (needsRestart?.served !== false) {
    return {
      ...words,
      text: "Its holder is an older one, which this Bazhen can't serve in full. A new shell runs on a current one.",
    };
  }
  const why = "This Bazhen can't speak to its holder, so the shell can't be shown here.";
  const pid = needsRestart.holderPid;
  const opened = asPsPrints(openedAt);
  if (pid === null || opened === null) {
    return { ...words, text: `${why} It keeps running until its holder's process is ended.` };
  }
  return {
    ...words,
    text:
      `${why} It keeps running until process ${pid} is ended. Before you end it, check that this ` +
      "shows a command ending in bazhen-holder, started as the shell opened or moments later, at " +
      `${opened} UTC. One started long after that isn't this shell's, so leave it be:`,
    command: `env TZ=UTC0 LC_ALL=C ps -o comm=,lstart= -p ${pid}`,
  };
}

/** What an open shell standing as `kind` says of itself, or null when its terminal says it all. */
export function shellNotice(
  kind: StandingKind,
  shell: OpenShell,
  now: number,
): ShellNoticeWords | null {
  switch (kind) {
    case "running":
    case "idle":
      return null;
    case "starting":
      return { tone: "neutral", title: "Starting…", text: `in ${shell.cwd}` };
    case "not-answering":
      return {
        tone: "caution",
        title: "Not answering.",
        text: `Its terminal process hasn't answered, and the shell holds a start slot until it does.${givesUp(shell, now)}`,
      };
    case "closing":
      return {
        tone: "neutral",
        title: "Closing…",
        text: shell.started === false ? "Its start slot is free." : "",
      };
    case "gave-up":
      return {
        tone: "danger",
        title: "Failed to start.",
        text: "Its terminal process never answered, so Bazhen gave up and freed its start slot.",
      };
    case "close-unanswered":
      return {
        tone: "danger",
        title: "Failed to start.",
        text:
          "It was closed, but its terminal process isn't answering, so Bazhen can't tell that it " +
          "stopped. Its start slot is free. Dismiss closes it by force.",
      };
    case "failed":
      return {
        tone: "danger",
        title: "Failed to start.",
        text: shell.failure === null ? "" : FAILED[shell.failure.reason],
      };
    case "lost":
      return {
        tone: "caution",
        title: "Lost its terminal.",
        text: shell.retypeable
          ? "Restart opens a new shell in the same folder and types its last command, without running it."
          : "Restart opens a new shell in the same folder.",
      };
    case "needs-restart":
      return onOldHolder(shell);
    case "unknown":
      return {
        tone: "caution",
        title: "Can't be read.",
        text: "Bazhen can't tell how this shell stands.",
      };
    case "exited":
    case "closed":
      break;
  }
  return { tone: "neutral", title: "This shell has ended.", text: "" };
}

/** Whether there is a terminal to show: the daemon lets a view attach in these states alone. */
export const hasTerminal = ({ state, needsRestart }: OpenShell): boolean =>
  (state === "running" || state === "unknown" || state === "exited") &&
  needsRestart?.served !== false;
