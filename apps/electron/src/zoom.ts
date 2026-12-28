/** A key pressed, as Electron tells main of one before the page has it. */
export interface Press {
  readonly type: string;
  /** What it types. */
  readonly key: string;
  /** Where it sits, by what a US keyboard has there. */
  readonly code: string;
  readonly shift: boolean;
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
 * where a shell undoes with it. A key among the chords `given` to actions in config.toml, as the
 * daemon writes them, is the page's.
 */
export function zoomedBy(
  press: Press,
  level: number,
  mac: boolean,
  given: readonly string[] = [],
): number | null {
  const held = mac ? press.meta && !press.control : press.control && !press.meta;
  if (press.type !== "keyDown" || !held || press.alt) return null;
  const chord = chordOf(press);
  if (given.some((one) => one.replace(/^mod\+/, mac ? "meta+" : "ctrl+shift+") === chord))
    return null;
  if (isNought(press, mac)) return 0;
  if (press.key === "+" || press.key === "=") return Math.min(level + STEP, MOST);
  if (press.key === "-") return Math.max(level - STEP, LEAST);
  return null;
}

/** The zoom's keys in a chord, by where they sit, as the page takes them. */
const KEYS: Readonly<Record<string, string>> = { Digit0: "0", Minus: "-", Equal: "=" };

const chordOf = ({ control, shift, meta, code }: Press) =>
  [control && "ctrl", shift && "shift", meta && "meta", KEYS[code]].filter(Boolean).join("+");

/**
 * Whether it is Ctrl or Cmd with 0, also where a keyboard types 0 with Shift alone. Ctrl+Shift+0 is
 * the page's.
 */
const isNought = ({ key, code, shift }: Press, mac: boolean) =>
  shift ? mac && key === "0" : key === "0" || code === "Digit0";
