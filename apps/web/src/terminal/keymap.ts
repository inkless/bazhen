import type { KeyTextRow } from "@bazhen/protocol/web";
import { MODIFIERS, canonical } from "@bazhen/web-ui/keys.ts";

/** The parts of a keyboard event a key map reads. */
export interface KeyChord {
  readonly type: string;
  readonly key: string;
  readonly shiftKey: boolean;
  readonly ctrlKey: boolean;
  readonly altKey: boolean;
  readonly metaKey: boolean;
  readonly isComposing: boolean;
  /** 229 while an IME is composing; Safari reports a composition's final key this way. */
  readonly keyCode: number;
}

/** Chords, written like kitty's `map` (`shift+enter`), to the text the terminal is sent for them. */
export type KeyMap = ReadonlyMap<string, string>;

/**
 * xterm.js sends a bare CR for Shift+Enter, the same as Enter, so the TUIs can't tell it was
 * Shift+Enter; ESC CR is what Claude Code and Codex both take as a newline.
 */
export const DEFAULT_KEY_MAP: KeyMap = new Map([["shift+enter", "\x1b\r"]]);

/** On Apple's platforms Cmd+. is also Esc, as in macOS, for an iPad keyboard, which has no Esc. */
export const APPLE_KEY_MAP: KeyMap = new Map([...DEFAULT_KEY_MAP, ["meta+.", "\x1b"]]);

const QUOTED_MAX = 40;

/** Stored text as a problem repeats it: cut short, as it may be of any length. */
export const brief = (text: string) =>
  text.length > QUOTED_MAX ? `${text.slice(0, QUOTED_MAX - 1)}…` : text;

/** Chords to their text over another key map's, or to `null` to unbind them there. */
export type KeyChanges = ReadonlyMap<string, string | null>;

export const NO_CHANGES: KeyChanges = new Map();

/**
 * What a terminal's keys send: the platform's built-in ones, under what config.toml binds on every
 * device, under the device's `own`. A chord unbound is left to xterm.js.
 */
export function keyMapFrom(apple: boolean, served: readonly KeyTextRow[], own: KeyChanges): KeyMap {
  const map = new Map(apple ? APPLE_KEY_MAP : DEFAULT_KEY_MAP);
  for (const [chord, text] of [...served.map((row) => [row.id, row.text] as const), ...own]) {
    if (text === null) map.delete(chord);
    else map.set(chord, text);
  }
  return map;
}

export type ParsedKeyChanges = { ok: true; changes: KeyChanges } | { ok: false; error: string };

/** A device's own keys as it stored them; with any invalid entry they are rejected whole. */
export function parseKeyChanges(raw: unknown): ParsedKeyChanges {
  if (typeof raw !== "object" || raw === null || Array.isArray(raw)) {
    return { ok: false, error: "not an object of chord to text" };
  }
  const changes = new Map<string, string | null>();
  for (const [chord, text] of Object.entries(raw)) {
    const name = canonical(chord, "terminal");
    if (name === null) return { ok: false, error: `unknown chord "${brief(chord)}"` };
    if (text !== null && typeof text !== "string") {
      return { ok: false, error: `"${brief(chord)}" must map to a string, or null to unbind it` };
    }
    changes.set(name, text);
  }
  return { ok: true, changes };
}

/** The text `event` is bound to, or null to leave it to xterm.js. */
export function matchKey(event: KeyChord, map: KeyMap): string | null {
  if (event.type !== "keydown" || event.isComposing || event.keyCode === 229) return null;
  const held = MODIFIERS.filter((m) => event[`${m}Key`]);
  return map.get([...held, event.key.toLowerCase()].join("+")) ?? null;
}
