/** A key pressed, as Electron tells main of one before the page has it. */
export interface Press {
  readonly type: string;
  /** What it types. */
  readonly key: string;
  readonly control: boolean;
  readonly meta: boolean;
  readonly alt: boolean;
}

/** What Chromium's own zoom steps by, in levels, each a fifth more than the one before. */
const STEP = 0.5;
/** From about half the size to three times it. */
const LEAST = -3.5;
const MOST = 6;

/**
 * The zoom level `press` takes the page to from `level`, or null when it is no zoom key: Ctrl, or
 * Cmd on a Mac, with +, - or 0, and = as it is + without its Shift. Ctrl+_ is left to the terminal,
 * where a shell undoes with it.
 */
export function zoomedBy(press: Press, level: number, mac: boolean): number | null {
  const held = mac ? press.meta && !press.control : press.control && !press.meta;
  if (press.type !== "keyDown" || !held || press.alt) return null;
  if (press.key === "0") return 0;
  if (press.key === "+" || press.key === "=") return Math.min(level + STEP, MOST);
  if (press.key === "-") return Math.max(level - STEP, LEAST);
  return null;
}
