import { spawn } from "node:child_process";
import { homedir } from "node:os";
import { isAbsolute } from "node:path";
import type { Readable } from "node:stream";

/** All this ever runs, each of a `bazhen` that is named by its whole path. */
const COMMANDS = {
  start: ["start", "--login-env"],
  find: ["find", "--login-env"],
  install: ["install", "--json"],
  installAlone: ["install", "--json", "--no-command"],
} as const;

/** The most that is kept of what it says, in characters: the last of it, where the reason is. */
const SAID_MAX = 16_384;
/** How long what was written last may take to come once the program has ended. */
const LAST_WORDS_MS = 500;

/** What came of a program that ran to its end. */
export interface Ran {
  /** Null where there is none, as with one that couldn't be started. */
  readonly code: number | null;
  readonly answer: string;
  readonly said: string;
}

/** A program that was started, as far as hearing it out needs it. */
export interface Running {
  // Node makes neither where the app can open no more files.
  readonly stdout?: Readable;
  readonly stderr?: Readable;
  on(event: "error", listener: (error: Error) => void): unknown;
  on(event: "exit" | "close", listener: (code: number | null) => void): unknown;
}

/** Hears `program` out; `says` is told all it said for a person so far, each time more comes. */
export function heardOut(program: Running, says: (said: string) => void): Promise<Ran> {
  return new Promise((resolve) => {
    let answer = "";
    let said = "";
    let isOver = false;
    const over = (code: number | null) => {
      if (isOver) return;
      isOver = true;
      resolve({ code, answer, said });
    };
    // Each of the three ends the app if it fails and nobody hears of it. How the program ended is
    // told by the program itself, so a stream's own failure adds nothing.
    program.on("error", (error) => {
      said ||= `It couldn't be started: ${error.message}`;
      over(null);
    });
    program.stdout?.on("error", () => undefined);
    program.stderr?.on("error", () => undefined);
    program.stdout?.setEncoding("utf8").on("data", (text: string) => {
      answer = `${answer}${text}`.slice(-SAID_MAX);
    });
    program.stderr?.setEncoding("utf8").on("data", (text: string) => {
      if (isOver) return;
      said = `${said}${text}`.slice(-SAID_MAX);
      says(said);
    });
    program.on("exit", (code) => void setTimeout(() => over(code), LAST_WORDS_MS));
    program.on("close", (code) => over(code));
  });
}

/**
 * Runs `bazhen` with one of the commands above and hears it out, however long it takes. Nobody gets
 * hold of it: it ends by itself, and goes on alone if the app is quit.
 */
async function run(
  bazhen: string,
  command: keyof typeof COMMANDS,
  says: (said: string) => void,
  env: NodeJS.ProcessEnv,
): Promise<Ran> {
  if (!isAbsolute(bazhen)) throw new Error(`${bazhen} isn't a whole path`);
  return heardOut(
    // The app's own variables are for `bazhen` to leave out, which it does before all else.
    spawn(bazhen, COMMANDS[command], { cwd: homedir(), env, stdio: ["ignore", "pipe", "pipe"] }),
    says,
  );
}

/** What came of a start. */
export type Started =
  | {
      readonly kind: "runs";
      /** Where that Bazhen answers. */
      readonly socket: string;
      /** What the person has to know of it, in its own words; null where there is nothing. */
      readonly warning: string | null;
    }
  | { readonly kind: "failed"; readonly why: string };

/**
 * Has `bazhen` start Bazhen, unless one runs, as the person's login shell would. `says` is told what
 * it says for a person meanwhile.
 */
export async function started(
  bazhen: string,
  says: (said: string) => void,
  env: NodeJS.ProcessEnv = process.env,
): Promise<Started> {
  return startedBy(await run(bazhen, "start", says, env));
}

/** What a start that went as `ran` came to: by its code first, then by its answer (`AppStart`). */
export function startedBy({ code, answer, said }: Ran): Started {
  const why = said.trim();
  if (code !== 0) return { kind: "failed", why: why || "It ended without saying why." };
  const told = answerIn(answer);
  if (told === null) return { kind: "failed", why: why || "It didn't say where Bazhen answers." };
  // Of a Bazhen that ran already, a shell that gave this start no answer says nothing.
  const isWarned = told.failed && !told.already;
  return { kind: "runs", socket: told.socket, warning: isWarned ? why : null };
}

/** The fields of the JSON object in `text`; null where it holds none. */
function fieldsIn(text: string): Partial<Record<string, unknown>> | null {
  try {
    const told: unknown = JSON.parse(text);
    return typeof told === "object" && told !== null ? { ...told } : null;
  } catch {
    return null;
  }
}

/** What the app goes by of the answer. Where the page is, that Bazhen's health says too. */
function answerIn(text: string) {
  const told = fieldsIn(text);
  if (told === null) return null;
  const { socket, already, failed } = told;
  if (typeof socket !== "string" || !isAbsolute(socket)) return null;
  return { socket, already: already === true, failed: failed !== undefined };
}

/** What the person's login shell says of a `bazhen`. */
export interface Found {
  /** The one it would run, by its whole path; null where there is none. */
  readonly bazhen: string | null;
  /** The `PATH` of the person's terminals; null where that isn't known. */
  readonly path: string | null;
  /** Whether it gave no answer, so that there may be one all the same. */
  readonly isSilent: boolean;
}

/** Has `bazhen` ask the person's login shell which one it would run (`AppFind`). None is run. */
export async function found(bazhen: string, env: NodeJS.ProcessEnv = process.env): Promise<Found> {
  const { code, answer } = await run(bazhen, "find", () => undefined, env);
  const told = code === 0 ? fieldsIn(answer) : null;
  const { bazhen: named, path } = told ?? {};
  return {
    bazhen: typeof named === "string" && isAbsolute(named) ? named : null,
    path: typeof path === "string" ? path : null,
    isSilent: told === null || told["failed"] !== undefined,
  };
}

/**
 * Has `bazhen` put itself, and what is beside it, where the person's own Bazhen is kept, with the
 * command in their terminals where `isLinked` (`AppInstall`). Gives the folder it is in then, and fails
 * with its own words.
 */
export async function putHere(
  bazhen: string,
  isLinked: boolean,
  env: NodeJS.ProcessEnv = process.env,
): Promise<string> {
  const command = isLinked ? "install" : "installAlone";
  const { code, answer, said } = await run(bazhen, command, () => undefined, env);
  const folder = code === 0 ? fieldsIn(answer)?.["folder"] : undefined;
  if (typeof folder === "string" && isAbsolute(folder)) return folder;
  throw new Error(said.trim() || "It didn't say where it put Bazhen.");
}
