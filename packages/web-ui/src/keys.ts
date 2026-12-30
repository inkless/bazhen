/** Whether `userAgent` is an Apple platform's; iPadOS's Safari names itself a Mac. */
export const isApple = (userAgent: string) => /Macintosh|iPhone|iPad|iPod/.test(userAgent);

/**
 * Whether it is an iPhone or an iPad, whatever browser is on it: an iPad names itself a Mac, but no
 * Mac has a touch screen.
 */
export const isAppleTouch = (userAgent: string, maxTouchPoints: number) =>
  isApple(userAgent) && maxTouchPoints > 1;

/** The modifiers a chord names, in the order `canonical` writes them. */
export const MODIFIERS = ["ctrl", "alt", "shift", "meta"] as const;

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
