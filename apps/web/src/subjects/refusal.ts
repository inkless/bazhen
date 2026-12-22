import { BusyShell } from "@bazhen/protocol/web";

const BusyShells = BusyShell.array();

/** What a refusal is acted on by: the daemon's code, and the programs a `busy` one found running. */
export function refusalOf(error: unknown): { code: unknown; busy: readonly BusyShell[] } {
  const problem: unknown = Reflect.get(Object(error), "problem");
  const busy = BusyShells.safeParse(Reflect.get(Object(problem), "busy"));
  return { code: Reflect.get(Object(problem), "code"), busy: busy.success ? busy.data : [] };
}
