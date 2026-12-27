/** What can stand at the right of an agent's terminal, one at a time. */
export type RightPanel = "details" | "changes";

/** How wide a panel was made, in px; null for as wide as it is until someone does. */
export type PanelWidths = Readonly<Record<RightPanel, number | null>>;

/** The least width each can have, in px. */
export const LEAST_WIDTH: Readonly<Record<RightPanel, number>> = { details: 320, changes: 400 };

/** The panels of every agent and shell on this device. */
export interface PanelsState {
  /**
   * What is open at the right, kept on this device: null for nothing, undefined until the person
   * opens, closes or sizes one.
   */
  readonly right: RightPanel | null | undefined;
  /** Kept on this device too. */
  readonly widths: PanelWidths;
  /**
   * How it may cover the terminal, for as long as the page stays where it is: at "full" size, or, as
   * it was "asked" for with no room beside it, until there is. Null leaves the terminal in view, so
   * a panel with no room beside it isn't seen.
   */
  readonly over: "asked" | "full" | null;
}

/** Where a panel stands: whether it is seen, and with the whole room, asked for or for want of any other. */
export interface Standing {
  readonly isShown: boolean;
  readonly isFull: boolean;
}

export interface PanelsStore {
  readonly current: () => PanelsState;
  /** Opens a panel at its own size, in place of the one there. */
  readonly open: (panel: RightPanel, hasRoom: boolean) => void;
  readonly close: () => void;
  /** Gives the open one the whole room. */
  readonly fill: (panel: RightPanel) => void;
  /** Makes the open one `width` wide, or null as wide as it was at first. */
  readonly size: (panel: RightPanel, width: number | null) => void;
  /** Brings the terminal back in view: what is open goes beside it, or isn't seen without the room. */
  readonly uncover: () => void;
  /** Calls `wake` on each change, until the returned stop. */
  readonly watch: (wake: () => void) => () => void;
}

/** Where what is open is kept: the host's storage, of which this layer sees no more than this. */
interface PanelsStorage {
  readonly read: (key: string) => string | null;
  readonly write: (key: string, value: string) => void;
}

export const PANELS_KEY = "bazhen.panels";

/** Where the width of Details was kept before each panel had one. */
export const OLD_WIDTH_KEY = "bazhen.detailsWidth";

type Kept = Pick<PanelsState, "right" | "widths">;

/** A width that `panel` can have, or null. */
function widthOf(panel: RightPanel, value: unknown): number | null {
  return Number.isInteger(value) && Number(value) >= LEAST_WIDTH[panel] ? Number(value) : null;
}

/** What stored values say, each by itself, of which any may be missing or unreadable. */
export function parseKept(stored: string | null, oldWidth: string | null): Kept {
  let value: unknown = null;
  try {
    value = JSON.parse(stored ?? "null");
  } catch {
    // Nothing was kept.
  }
  const kept = (key: string, of: unknown = value): unknown => Reflect.get(Object(of), key);
  const right = kept("right");
  const widths = kept("widths");
  const details = kept("details", widths);
  return {
    right: right === "changes" || right === "details" || right === null ? right : undefined,
    widths: {
      details: widthOf("details", details === undefined ? Number(oldWidth ?? Number.NaN) : details),
      changes: widthOf("changes", kept("changes", widths)),
    },
  };
}

/**
 * Where `panel` stands, given whether it has room beside the terminal, and whether it is open until
 * the person has said.
 */
export function standing(
  { right, over }: Pick<PanelsState, "right" | "over">,
  panel: RightPanel,
  { hasRoom, isUsual = false }: { hasRoom: boolean; isUsual?: boolean },
): Standing {
  const isOpen = right === undefined ? isUsual : right === panel;
  const isShown = isOpen && (hasRoom || over !== null);
  return { isShown, isFull: isShown && (over === "full" || !hasRoom) };
}

/** One for the whole page, so that what is open stays open on the next agent. */
export function createPanels(storage: PanelsStorage): PanelsStore {
  const kept = parseKept(storage.read(PANELS_KEY), storage.read(OLD_WIDTH_KEY));
  let state: PanelsState = { ...kept, over: null };
  const wakes = new Set<() => void>();
  const change = (next: PanelsState) => {
    const { right, widths } = next;
    const isKept = right === state.right && widths === state.widths;
    if (isKept && next.over === state.over) return;
    if (!isKept) storage.write(PANELS_KEY, JSON.stringify({ right, widths }));
    state = next;
    for (const wake of wakes) wake();
  };
  return {
    current: () => state,
    open: (right, hasRoom) => change({ ...state, right, over: hasRoom ? null : "asked" }),
    close: () => change({ ...state, right: null, over: null }),
    fill: (right) => change({ ...state, right, over: "full" }),
    size(right, width) {
      if (width === state.widths[right]) return;
      change({ ...state, right, widths: { ...state.widths, [right]: width } });
    },
    uncover: () => change({ ...state, over: null }),
    watch(wake) {
      wakes.add(wake);
      return () => {
        wakes.delete(wake);
      };
    },
  };
}
