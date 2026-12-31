import { BusyShell, FieldRefused } from "@bazhen/protocol/web";

const BusyShells = BusyShell.array();
const FieldsRefused = FieldRefused.array();

interface Refusal {
  /** The daemon's code. */
  readonly code: unknown;
  /** What the daemon says of it, where it answered. */
  readonly message: string | undefined;
  /** The programs a `busy` one found running. */
  readonly busy: readonly BusyShell[];
  /** What is wrong with each field, where it says so by field. */
  readonly fields: readonly FieldRefused[];
  /** What finishes a close that stands, though it failed at first; null for any other refusal. */
  readonly closing: string | null;
}

/** What a refusal is acted on by. */
export function refusalOf(error: unknown): Refusal {
  const problem: unknown = Reflect.get(Object(error), "problem");
  const read = (name: string): unknown => Reflect.get(Object(problem), name);
  const busy = BusyShells.safeParse(read("busy"));
  const fields = FieldsRefused.safeParse(read("fields"));
  const closing = read("closing");
  return {
    code: read("code"),
    message: typeof read("message") === "string" ? String(read("message")) : undefined,
    busy: busy.success ? busy.data : [],
    fields: fields.success ? fields.data : [],
    closing: typeof closing === "string" ? closing : null,
  };
}

/** What a refusal says when it carries no words of the daemon's. */
export const FAILED = "That didn't go through.";

/** The daemon's words for why an action failed, read from the error the action rejected with. */
export function failureOf(error: unknown): string {
  if (typeof error !== "object" || error === null || !("problem" in error)) return FAILED;
  const { problem } = error;
  if (typeof problem !== "object" || problem === null || !("message" in problem)) return FAILED;
  return typeof problem.message === "string" ? problem.message : FAILED;
}

/**
 * Whether the daemon itself said no. Any other failure may have come after it did what was asked:
 * an answer lost on its way back looks the same as a request that never arrived.
 */
export const saidNo = (error: unknown) => typeof refusalOf(error).code === "string";
