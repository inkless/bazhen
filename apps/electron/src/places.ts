import type { Press } from "./zoom.ts";

/**
 * The place in the strip that `press` goes to: Ctrl+Alt+1 to 9, or ⌘⌥1 to 9 on a Mac, the first
 * being 1; null for any other key.
 */
export function placeOf(press: Press, mac: boolean): number | null {
  const isHeld = mac ? press.meta && !press.control : press.control && !press.meta;
  if (press.type !== "keyDown" || !isHeld || !press.alt || press.shift) return null;
  const digit = /^Digit([1-9])$/.exec(press.code)?.[1];
  return digit === undefined ? null : Number(digit);
}

/** The key of the computer at `place`, as a person reads it; null past the ninth. */
export function keyOf(place: number, mac: boolean): string | null {
  if (place > 9) return null;
  return mac ? `⌘⌥${place}` : `Ctrl+Alt+${place}`;
}
