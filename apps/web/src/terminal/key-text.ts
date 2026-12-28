import { withCtrl } from "./bar-keys.ts";

type Key = Pick<
  KeyboardEvent,
  "key" | "code" | "shiftKey" | "ctrlKey" | "altKey" | "metaKey" | "getModifierState"
>;

const NAMED: Readonly<Record<string, string>> = { Enter: "\r", Tab: "\t", Backspace: "\x7f" };
/** As the default key map sends it. */
const SHIFT_ENTER = "\x1b\r";

/**
 * What a shell is sent for `event`, a key pressed before its terminal has focus to encode it: a
 * character, Enter, Tab, Backspace, or Ctrl with a letter. Null for any other key.
 */
export function keyText(event: Key): string | null {
  const { key, shiftKey, ctrlKey, altKey, metaKey } = event;
  // Windows says AltGr as Ctrl and Alt.
  const isPlain = event.getModifierState("AltGraph") || !(ctrlKey || altKey);
  if (metaKey) return null;
  // A named key, as `F1`, is told by its length; a character may be two units long.
  if (isPlain && /^.$/su.test(key)) return key;
  if (ctrlKey && !altKey && !shiftKey) return /^[a-z]$/i.test(key) ? withCtrl(key) : null;
  if (!isPlain) return null;
  if (shiftKey && key !== "Backspace") return key === "Enter" ? SHIFT_ENTER : null;
  return Object.hasOwn(NAMED, key) ? (NAMED[key] ?? null) : null;
}

/** Whether `event` has the browser paste, which it says in an event of its own. */
export const isPasteKey = ({ key, code, shiftKey, ctrlKey, metaKey }: Key): boolean =>
  (code === "KeyV" && (metaKey || (ctrlKey && shiftKey))) || (key === "Insert" && shiftKey);
