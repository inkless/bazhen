import { LIST, type ProgramRow, type TryProgramResponse } from "../../subjects/programs.ts";

const WHEN: Intl.DateTimeFormatOptions = { dateStyle: "medium", timeStyle: "short" };

/** `at` in the browser's own language and time zone. */
export const when = (at: string) => new Intl.DateTimeFormat(undefined, WHEN).format(new Date(at));

/** What runs a script, by its `#!` line: `env` looks it up when it is a bare name. */
function interpreterOf(text: string): string {
  const [program = "", ...rest] = (text.split("\n", 1)[0] ?? "").slice(2).trim().split(/\s+/);
  if (!program.endsWith("/env")) return program;
  return rest.find((word) => !word.startsWith("-") && !word.includes("=")) ?? program;
}

/** What confirming the script `text` leaves out: what runs it. */
export function covered(text: string): string {
  const by = interpreterOf(text);
  const found = by.includes("/") ? "" : " is found through PATH and";
  return `You confirm only this script. ${by}, which runs it,${found} can change without Bazhen asking you again.`;
}

const PARTS = { text: "text", path: "path", time_limit: "time limit" };
const LISTED = new Intl.ListFormat("en-GB");

/** Where a program stands, and what the person can do about it. */
export interface Standing {
  readonly said: string;
  /** What the button that shows its text says; null when there is nothing to show. */
  readonly read: string | null;
  /** Whether something confirmed runs under its name, to try. */
  readonly runs: boolean;
}

/** What taking a confirmation back is called: of a program, that it stops. */
const STOP = {
  button: "Stop",
  latest: "Latest confirmations and stops",
  refused: "It wasn't stopped",
  unknown: "It isn't known whether it stopped",
};

/** The same of the list of who is asked: "stop" could be read as asking the person no more. */
const USE_DEFAULT: typeof STOP = {
  button: "Use the default",
  latest: "Latest changes",
  refused: "The default isn't used",
  unknown: "It isn't known whether the default is used",
};

export const stopWords = (name: string) => (name === LIST ? USE_DEFAULT : STOP);

/** A confirmation of `name`, or its end, as the latest changes say it. */
export function changeOf(name: string, stopped: boolean): string {
  if (!stopped) return `${name} confirmed`;
  return name === LIST ? "Default used again" : `${name} stopped`;
}

/** Where the list of who is asked stands: what holds meanwhile is said beside it. */
function listStanding({ state, problem, confirmation, altered }: ProgramRow): Standing {
  const holds = confirmation === null || altered ? "" : " What you confirmed still holds.";
  if (altered && state !== "unusable" && state !== "unnamed") {
    return {
      said: "What you confirmed was changed in Bazhen's database. It doesn't hold until you confirm it again.",
      read: "Read and confirm",
      runs: false,
    };
  }
  const words: Record<ProgramRow["state"], Omit<Standing, "runs">> = {
    unconfirmed: {
      said: "Waiting for you. It changes nothing until you confirm it.",
      read: "Read and confirm",
    },
    stopped: {
      said: "The default is used. The file changes nothing until you confirm it again.",
      read: "Read and confirm",
    },
    confirmed: {
      said:
        confirmation === null
          ? "Confirmed."
          : `Confirmed on ${confirmation.deviceName}, ${when(confirmation.at)}.`,
      read: "Read",
    },
    changed: { said: `It changed since you confirmed it.${holds}`, read: "Read the change" },
    unusable: { said: `Can't be used: ${problem ?? "it can't be read"}.${holds}`, read: null },
    unnamed: {
      said: altered
        ? "The file is gone. What you confirmed was changed in Bazhen's database, so it doesn't hold."
        : "The file is gone. What you confirmed still holds, until you use the default.",
      read: null,
    },
  };
  return { ...words[state], runs: false };
}

export function standing(program: ProgramRow): Standing {
  if (program.id === LIST) return listStanding(program);
  const { state, changed, problem, confirmation, altered } = program;
  const runs = confirmation !== null && !altered;
  if (altered && (state === "confirmed" || state === "changed")) {
    return {
      said: "What you confirmed was changed in Bazhen's database. It doesn't run until you confirm it again.",
      read: "Read and confirm",
      runs,
    };
  }
  const words: Record<ProgramRow["state"], Omit<Standing, "runs">> = {
    unconfirmed: {
      said: "Waiting for you. It doesn't run until you confirm it.",
      read: "Read and confirm",
    },
    stopped: {
      said: "Stopped. It doesn't run until you confirm it again.",
      read: "Read and confirm",
    },
    confirmed: {
      said: runs
        ? `Confirmed on ${confirmation.deviceName}, ${when(confirmation.at)}.`
        : "Confirmed.",
      read: "Read",
    },
    changed: {
      said: `Its ${LISTED.format(changed.map((part) => PARTS[part]))} changed since you confirmed it. What you confirmed still runs.`,
      read: "Read the change",
    },
    unusable: {
      said: `Can't be confirmed: ${problem ?? "it can't be read"}.${runs ? " What you confirmed still runs." : ""}`,
      read: null,
    },
    unnamed: {
      said: altered
        ? "No longer named in config.toml. What you confirmed was changed in Bazhen's database, so it doesn't run."
        : "No longer named in config.toml. What you confirmed can still run, also if it's named again, until you stop it.",
      read: null,
    },
  };
  return { ...words[state], runs };
}

/** Where the person's rules for the approver go: beside `listFile`, the list of who is asked. */
export const rulesFile = (listFile: string | null) =>
  `${listFile?.slice(0, listFile.lastIndexOf("/") + 1) ?? ""}prompts/approver.md`;

/** How a try ended. */
export function tried({ exitCode, problem }: TryProgramResponse): string {
  if (problem !== null) return `The try failed: ${problem}.`;
  return exitCode === 0 ? "It ran and ended well." : `It ran and ended with exit code ${exitCode}.`;
}

export const messageOf = (error: unknown) =>
  error instanceof Error ? error.message : String(error);
