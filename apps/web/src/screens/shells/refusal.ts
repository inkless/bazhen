import { BusyShell } from "@bazhen/protocol/web";

const BusyShells = BusyShell.array();

/**
 * What a screen acts on in a refusal: the daemon's code, and the program a `busy` one found in the
 * shell `id`.
 */
export function refusalOf(error: unknown, id: string): { code: unknown; program: string | null } {
  const problem: unknown = Reflect.get(Object(error), "problem");
  const busy = BusyShells.safeParse(Reflect.get(Object(problem), "busy"));
  return {
    code: Reflect.get(Object(problem), "code"),
    program: busy.success
      ? (busy.data.find((shell) => shell.terminalId === id)?.program ?? null)
      : null,
  };
}
