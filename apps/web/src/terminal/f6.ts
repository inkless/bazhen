import { type KeyChord, type KeyMap, matchKey } from "./keymap.ts";

/** What xterm.js reads of the platform to decide what a key with Alt sends. */
export interface KeyPlatform {
  /** `navigator.platform` is a Mac's, as xterm.js reads it. */
  readonly mac: boolean;
  /** `navigator.platform` is Windows', as xterm.js reads it. */
  readonly windows: boolean;
  /** The terminal's `macOptionIsMeta`. */
  readonly macOptionIsMeta: boolean;
}

/** The platform as xterm.js 6.0.0 reads it from `navigator.platform` (src/common/Platform.ts). */
export const xtermPlatform = (platform: string, macOptionIsMeta: boolean): KeyPlatform => ({
  mac: ["Macintosh", "MacIntel", "MacPPC", "Mac68K"].includes(platform),
  windows: ["Windows", "Win16", "Win32", "WinCE"].includes(platform),
  macOptionIsMeta,
});

/** A keydown as F6 needs it: its chord, and whether AltGr is down. */
export interface F6Event extends KeyChord {
  getModifierState(key: string): boolean;
}

/**
 * The bytes xterm.js 6.0.0 sends for an F6 keydown, or "" where it sends none: CSI 17 ~, with the
 * modifiers as a parameter (src/common/input/Keyboard.ts, case 117), and nothing while an IME
 * composes or for a third-level shift, which it leaves to a keypress F6 never makes
 * (src/browser/CoreBrowserTerminal.ts, _keyDown and _isThirdLevelShift).
 */
export function f6Bytes(event: F6Event, platform: KeyPlatform): string {
  if (event.isComposing || event.keyCode === 229) return "";
  const { shiftKey: shift, altKey: alt, ctrlKey: ctrl, metaKey: meta } = event;
  const thirdLevel =
    (platform.mac && !platform.macOptionIsMeta && alt && !ctrl && !meta) ||
    (platform.windows && alt && ctrl && !meta) ||
    (platform.windows && event.getModifierState("AltGraph"));
  if (thirdLevel) return "";
  const modifiers = (shift ? 1 : 0) | (alt ? 2 : 0) | (ctrl ? 4 : 0) | (meta ? 8 : 0);
  return modifiers === 0 ? "\x1b[17~" : `\x1b[17;${modifiers + 1}~`;
}

/** A keyboard event, told from another by its key. */
const isKey = (event: Event): event is KeyboardEvent => "key" in event;

/**
 * Keeps F6 for the terminal while it holds focus, and returns the stop. React Aria's landmark
 * manager, there while a landmark such as the toasts' region is drawn, takes F6 on the document in
 * capture, before xterm.js sees it. The terminal is the product, so an F6 typed into it reaches the
 * program as it would with no landmark drawn: the text a user bound it to, or else what xterm.js
 * sends. Anywhere else F6 is left alone, to move between landmarks (docs/standards/ui.md).
 */
export function keepF6(
  page: { readonly window: EventTarget },
  holdsFocus: () => boolean,
  keyMap: () => KeyMap,
  platform: () => KeyPlatform,
  send: (text: string) => void,
): () => void {
  const key = (event: Event) => {
    if (!isKey(event) || event.key !== "F6" || !holdsFocus()) return;
    const bound = matchKey(event, keyMap());
    const text = bound ?? f6Bytes(event, platform());
    // Unbound, where xterm.js sends nothing it leaves the event alone, and so does this. A binding,
    // even to nothing, swallows the key, as the terminal's own key handler does.
    if (bound === null && text === "") return;
    // The window's capture comes before the document's, so React Aria never sees it.
    event.stopPropagation();
    event.preventDefault();
    if (text !== "") send(text);
  };
  page.window.addEventListener("keydown", key, { capture: true });
  return () => page.window.removeEventListener("keydown", key, { capture: true });
}
