import { ask } from "./ask.ts";

/** The least time between two asks. */
export const ASK_AGAIN_MS = 2_000;

/**
 * Keeps the keys that config.toml gives to actions, as the Bazhen of the page at hand says them.
 * Another computer's answer is text from outside: all it can do is have the zoom leave a key.
 */
export function keysOf(now: () => number) {
  let held: { origin: string; at: number; chords: readonly string[] } | null = null;
  let isAsking = false;
  return {
    /** The chords the page at `origin` has actions on, but for its defaults. */
    given: (origin: string) => (held?.origin === origin ? held.chords : []),
    /** Reads them again where that is due. Without a pass there is nobody to ask. */
    async look(origin: string, pass: string | null): Promise<void> {
      const isDue = held?.origin !== origin || now() - held.at >= ASK_AGAIN_MS;
      if (pass === null || isAsking || !isDue) return;
      isAsking = true;
      const at = now();
      const chords = await ask(origin, "/v1/keys", "GET", pass).then(chordsIn, () => []);
      held = { origin, at, chords };
      isAsking = false;
    },
  };
}

function chordsIn(said: string): readonly string[] {
  try {
    const { app }: { app?: unknown } = Object(JSON.parse(said));
    const actions: unknown[] = Array.isArray(app) ? app : [];
    return actions.flatMap((action) => {
      const chords: unknown = Object(action).chords;
      return Array.isArray(chords) ? chords.filter((one) => typeof one === "string") : [];
    });
  } catch {
    return [];
  }
}
