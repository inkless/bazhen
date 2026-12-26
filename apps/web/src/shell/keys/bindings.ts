import type { AppKey, KeyProblemRow } from "@bazhen/protocol/web";
import { canonical, chordKeys } from "@bazhen/web-ui/keys.ts";
import type { ServedKeys } from "../../subjects/keys.ts";
import { DEFAULT_BINDINGS, DESKTOP_BINDINGS } from "./table.ts";

/** Nothing set: every key keeps its default. */
export const NOTHING_SERVED: ServedKeys = {
  app: [],
  terminal: [],
  problems: [],
  problemCount: 0,
  keysFileLeft: false,
};

/** The most problems shown; the rest are counted. */
export const PROBLEMS_SHOWN = 20;

/** The app's keys as they are now, on one platform. */
export interface AppBindings {
  /** One entry for each action, the person's before the defaults, as a press is matched. */
  readonly keys: readonly AppKey[];
  readonly problems: readonly KeyProblemRow[];
  /** Null when how many there are can't be read. */
  readonly problemCount: number | null;
}

/** What Shift types on a US keyboard, by the key it is typed with. */
const UNSHIFTED: ReadonlyMap<string, string> = new Map(
  "!1 @2 #3 $4 %5 ^6 &7 *8 (9 )0 _- {[ }] |\\ :; \"' <, >. ?/ ~`"
    .split(" ")
    .map((pair) => [pair.charAt(0), pair.charAt(1)]),
);

/**
 * The keys `chord` is on this platform, one way for each press, or null for no chord. With Shift
 * and another modifier a key is read by where it sits, so Ctrl+Shift+? is Ctrl+Shift+/; without
 * one it is read by what it types, so Shift+? is ?.
 */
export function pressOf(chord: string, apple: boolean): string | null {
  const taken = canonical(chord, "app");
  if (taken === null) return null;
  const modifiers = chordKeys(taken, apple).split("+");
  const key = modifiers.pop() ?? "";
  if (!modifiers.includes("shift")) return [...modifiers, key].join("+");
  if (modifiers.length > 1) return [...modifiers, UNSHIFTED.get(key) ?? key].join("+");
  return UNSHIFTED.has(key) ? key : `shift+${key}`;
}

/** An action as config.toml would write it: bare when TOML takes it bare, as the daemon names keys. */
const written = (action: string) =>
  `keys.app.${/^[A-Za-z0-9_-]+$/.test(action) ? action : JSON.stringify(action)}`;

/**
 * The person's keys over the defaults. An action config.toml binds has only its keys there, and none
 * when they are none; any other keeps its defaults but those whose press the person gave to
 * another action. An action this app hasn't is a problem: the daemon serves any name of the form.
 */
export function bindingsFrom(served: ServedKeys, apple: boolean, desktop: boolean): AppBindings {
  const table = desktop ? DESKTOP_BINDINGS : DEFAULT_BINDINGS;
  const known = new Set<string>(table.map(({ action }) => action));
  const own = served.app
    .filter(({ id }) => known.has(id))
    .map(({ id, chords }) => ({ action: id, chords }));
  const unknown = served.app.filter(({ id }) => !known.has(id));
  const bound = new Set(own.map(({ action }) => action));
  const taken = new Set(own.flatMap(({ chords }) => chords.map((c) => pressOf(c, apple))));
  const defaults = table
    .filter(({ action }) => !bound.has(action))
    .map(({ action, chords }) => ({
      action,
      chords: chords.filter((chord) => !taken.has(pressOf(chord, apple))),
    }));
  const problems = [
    ...served.problems,
    ...unknown.map(({ id }) => ({
      id: `app.${id}`,
      key: written(id),
      problem: "this app has no such action",
    })),
  ];
  return {
    keys: [...own, ...defaults],
    problems: problems.slice(0, PROBLEMS_SHOWN),
    problemCount: served.problemCount === null ? null : served.problemCount + unknown.length,
  };
}
