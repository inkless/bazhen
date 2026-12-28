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
