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
 * Shift+Enter; ESC CR is what Claude Code and Codex both take as a newline (foundation-design §5.9).
 */
export const DEFAULT_KEY_MAP: KeyMap = new Map([["shift+enter", "\x1b\r"]]);

/** On Apple's platforms Cmd+. is also Esc, as in macOS, for an iPad keyboard, which has no Esc. */
export const APPLE_KEY_MAP: KeyMap = new Map([...DEFAULT_KEY_MAP, ["meta+.", "\x1b"]]);

/** Whether `userAgent` is an Apple platform's; iPadOS's Safari names itself a Mac. */
export const isApple = (userAgent: string) => /Macintosh|iPhone|iPad|iPod/.test(userAgent);

const MODIFIERS = ["ctrl", "alt", "shift", "meta"] as const;

/** Which chords a key map takes: a terminal's, the event the browser sees, or an app's. */
export type Chords = "terminal" | "app";

/** The longest chord, in UTF-8 bytes, as the daemon caps it. */
const CHORD_MAX = 64;

/** An app's chords also take `mod`, ⌘ on Apple's platforms and Ctrl+Shift elsewhere. */
const APP_MODIFIERS = ["mod", ...MODIFIERS] as const;
const MOD_ON_APPLE: readonly string[] = ["meta"];
const MOD_OFF_APPLE: readonly string[] = ["ctrl", "shift"];

/** The keys a chord names by more than one character, as `KeyboardEvent.key` has them, lowercase. */
export const NAMED_KEYS: ReadonlySet<string> = new Set([
  "enter",
  "tab",
  "escape",
  "backspace",
  "delete",
  "insert",
  "home",
  "end",
  "pageup",
  "pagedown",
  "arrowup",
  "arrowdown",
  "arrowleft",
  "arrowright",
  "contextmenu",
  ...Array.from({ length: 24 }, (_, i) => `f${i + 1}`),
]);

export type ParsedKeyMap = { ok: true; map: KeyMap } | { ok: false; error: string };

/**
 * A user's bindings over `defaults`; a map with any invalid entry is rejected whole. A chord bound
 * to `null` is unbound, which leaves the key to xterm.js.
 */
export function parseKeyMap(raw: unknown, defaults: KeyMap = DEFAULT_KEY_MAP): ParsedKeyMap {
  if (typeof raw !== "object" || raw === null || Array.isArray(raw)) {
    return { ok: false, error: "a key map is an object of chord to text" };
  }
  const map = new Map(defaults);
  for (const [chord, text] of Object.entries(raw)) {
    const name = canonical(chord, "terminal");
    if (name === null) return { ok: false, error: `unknown chord "${chord}"` };
    if (text === null) map.delete(name);
    else if (typeof text === "string") map.set(name, text);
    else return { ok: false, error: `"${chord}" must map to a string, or null to unbind it` };
  }
  return { ok: true, map };
}

/** The text `event` is bound to, or null to leave it to xterm.js. */
export function matchKey(event: KeyChord, map: KeyMap): string | null {
  if (event.type !== "keydown" || event.isComposing || event.keyCode === 229) return null;
  const held = MODIFIERS.filter((m) => event[`${m}Key`]);
  return map.get([...held, event.key.toLowerCase()].join("+")) ?? null;
}

/**
 * `Shift+Ctrl+Enter` → `ctrl+shift+enter`, so chords compare however they were written. An app's
 * `mod` takes no `ctrl`, `shift` or `meta` beside it, which would make it another chord's keys.
 */
export function canonical(chord: string, chords: Chords): string | null {
  if (new TextEncoder().encode(chord).length > CHORD_MAX) return null;
  const modifiers: readonly string[] = chords === "app" ? APP_MODIFIERS : MODIFIERS;
  const parts = chord.toLowerCase().split("+");
  const written = parts.pop();
  // `space` names the key the browser names " ".
  const key = written === "space" ? " " : written;
  if (key === undefined || !isKey(key) || parts.some((p) => !modifiers.includes(p))) return null;
  const standsFor = [...MOD_ON_APPLE, ...MOD_OFF_APPLE];
  if (parts.includes("mod") && parts.some((p) => standsFor.includes(p))) return null;
  return [...modifiers.filter((m) => parts.includes(m)), key].join("+");
}

/**
 * The keys an app chord `canonical` took is on Apple's platforms or elsewhere: `mod+k` is `meta+k`
 * on Apple's and `ctrl+shift+k` elsewhere, and a chord without `mod` is itself.
 */
export function chordKeys(chord: string, apple: boolean): string {
  const parts = chord.split("+");
  const key = parts.pop() ?? "";
  const standsFor = parts.includes("mod") ? (apple ? MOD_ON_APPLE : MOD_OFF_APPLE) : [];
  return [...MODIFIERS.filter((m) => parts.includes(m) || standsFor.includes(m)), key].join("+");
}

/** One character, or the name of a key that has none. */
function isKey(key: string): boolean {
  const first = key.codePointAt(0);
  return (first !== undefined && String.fromCodePoint(first) === key) || NAMED_KEYS.has(key);
}
