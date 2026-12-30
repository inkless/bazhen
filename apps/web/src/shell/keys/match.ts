import type { AppKey } from "@bazhen/protocol/web";
import { canonical, chordKeys } from "@bazhen/web-ui/keys.ts";

/** A keydown as an app key reads it: its chord, and which key was pressed, by where it sits. */
export interface AppKeyEvent {
  readonly type: string;
  readonly key: string;
  readonly code: string;
  readonly shiftKey: boolean;
  readonly ctrlKey: boolean;
  readonly altKey: boolean;
  readonly metaKey: boolean;
  readonly isComposing: boolean;
  /** 229 while an IME is composing; Safari reports a composition's final key this way. */
  readonly keyCode: number;
}

const MODIFIERS = ["ctrl", "alt", "shift", "meta"] as const;

const LETTERS = "abcdefghijklmnopqrstuvwxyz".split("");
const DIGITS = "0123456789".split("");

/**
 * The key a chord names, by where it sits on a US keyboard, as `KeyboardEvent.code` names it. A
 * chord with a modifier is matched by this, not by the character the key types: off Apple's
 * platforms Mod holds Shift, so Ctrl+Shift+/ types "?", and on a Mac Option+K types "˚".
 */
export const PRESS_CODES: Readonly<Record<string, string>> = {
  ...Object.fromEntries(LETTERS.map((c) => [c, `Key${c.toUpperCase()}`])),
  ...Object.fromEntries(DIGITS.map((d) => [d, `Digit${d}`])),
  "/": "Slash",
  ";": "Semicolon",
  "[": "BracketLeft",
  "]": "BracketRight",
  ",": "Comma",
  ".": "Period",
  "`": "Backquote",
  "-": "Minus",
  "=": "Equal",
  "'": "Quote",
  "\\": "Backslash",
};

/**
 * The action `event` is bound to in `bindings`, or null. `typing` says focus is where a key types
 * text, a terminal or a field, where a key without Ctrl, Alt or Meta is the text's, never the app's.
 * F6 is never an app key: it is the terminal's while one has focus, and moves between landmarks
 * everywhere else, so this listener and those never take the same key.
 */
export function matchAppKey(
  event: AppKeyEvent,
  bindings: readonly AppKey[],
  apple: boolean,
  typing: boolean,
): string | null {
  if (event.type !== "keydown" || event.isComposing || event.keyCode === 229) return null;
  if (event.key === "F6") return null;
  const held = MODIFIERS.filter((m) => event[`${m}Key`]);
  for (const { action, chords } of bindings) {
    if (chords.some((chord) => pressed(chord, event, held, apple, typing))) return action;
  }
  return null;
}

function pressed(
  chord: string,
  event: AppKeyEvent,
  held: readonly string[],
  apple: boolean,
  typing: boolean,
): boolean {
  const taken = canonical(chord, "app");
  if (taken === null) return false;
  const modifiers = chordKeys(taken, apple).split("+");
  const key = modifiers.pop() ?? "";
  const typed = !modifiers.some((m) => m === "ctrl" || m === "alt" || m === "meta");
  if (typed) {
    if (typing || held.some((m) => m !== "shift")) return false;
    const named = modifiers.includes("shift");
    if (named && !event.shiftKey) return false;
    if (event.shiftKey && !named && !shiftTypes(key)) return false;
    return event.key.toLowerCase() === key;
  }
  if (held.join("+") !== modifiers.join("+")) return false;
  const code = Object.hasOwn(PRESS_CODES, key) ? PRESS_CODES[key] : undefined;
  return code === undefined ? event.key.toLowerCase() === key : event.code === code;
}

/**
 * Whether Shift may have typed a typed chord's `key` when the chord doesn't name Shift: a character
 * Shift doesn't case, as "?" or a digit on a French layout. A letter's capital is `shift+k`'s, and
 * Shift never types a space or a named key.
 */
function shiftTypes(key: string): boolean {
  return key !== " " && key.toUpperCase() === key.toLowerCase();
}

/** What the page's focused element is, as far as whether a key typed there types text. */
export interface Focused {
  matches(selectors: string): boolean;
  readonly isContentEditable?: boolean;
  /** What is typed in it, where it is a field. */
  readonly value?: string;
}

const CARET_KEYS: ReadonlySet<string> = new Set([
  "ArrowUp",
  "ArrowDown",
  "ArrowLeft",
  "ArrowRight",
  "Home",
  "End",
  "PageUp",
  "PageDown",
  "Backspace",
  "Delete",
]);

/**
 * Whether `event` is `active`'s own editing: with any modifier, a key that moves the caret or
 * deletes is a text field's, as ⌘↑ goes to its start on a Mac. A terminal's field has no caret of
 * the page's, so the app takes its chords there as anywhere.
 */
export const editsField = (event: Pick<AppKeyEvent, "key">, active: Focused | null): boolean =>
  CARET_KEYS.has(event.key) &&
  typesText(active) &&
  active?.matches(".xterm-helper-textarea") !== true;

/**
 * Whether a key typed at `active` types text: a text field, a select, an editable element or a
 * terminal, whose xterm.js input is a textarea.
 */
export function typesText(active: Focused | null): boolean {
  if (active === null) return false;
  const fields =
    "textarea, select, input:not([type=button], [type=checkbox], [type=radio], [type=reset], " +
    "[type=submit], [type=range], [type=color], [type=file], [type=image])";
  return active.matches(fields) || active.isContentEditable === true;
}
