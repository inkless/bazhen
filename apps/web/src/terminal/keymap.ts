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

export type ParsedKeyMap = { ok: true; map: KeyMap } | { ok: false; error: string };

/**
 * A user's bindings over `defaults`; a map with any invalid entry is rejected whole. A chord bound
 * to `null` is unbound, which leaves the key to xterm.js.
 */
export function parseKeyMap(raw: unknown, defaults: KeyMap): ParsedKeyMap {
  if (typeof raw !== "object" || raw === null || Array.isArray(raw)) {
    return { ok: false, error: "not an object of chord to text" };
  }
  const map = new Map(defaults);
  for (const [chord, text] of Object.entries(raw)) {
    const name = canonical(chord, "terminal");
    if (name === null) return { ok: false, error: `unknown chord "${brief(chord)}"` };
    if (text === null) map.delete(name);
    else if (typeof text === "string") map.set(name, text);
    else
      return { ok: false, error: `"${brief(chord)}" must map to a string, or null to unbind it` };
  }
  return { ok: true, map };
}

/** The text `event` is bound to, or null to leave it to xterm.js. */
export function matchKey(event: KeyChord, map: KeyMap): string | null {
  if (event.type !== "keydown" || event.isComposing || event.keyCode === 229) return null;
  const held = MODIFIERS.filter((m) => event[`${m}Key`]);
  return map.get([...held, event.key.toLowerCase()].join("+")) ?? null;
}
