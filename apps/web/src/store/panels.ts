/** What can stand at the right of an agent's terminal, one at a time. */
export type RightPanel = "details" | "changes";

/** The panels of every agent and shell on this device. */
export interface PanelsState {
  /** What is open at the right, kept on this device; null for nothing. */
  readonly right: RightPanel | null;
  /**
   * How it may cover the terminal, for as long as the page stays where it is: at "full" size, or, as
   * it was "asked" for with no room beside it, until there is. Null leaves the terminal in view, so
   * a panel with no room beside it isn't seen.
   */
  readonly over: "asked" | "full" | null;
}

/** Where a panel stands: whether it is seen, and at full size. */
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
  readonly fill: () => void;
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

/** What a stored value says is open at the right: Details, where it can't be read. */
export function parseRight(stored: string | null): PanelsState["right"] {
  let value: unknown = null;
  try {
    value = JSON.parse(stored ?? "null");
  } catch {
    // The default.
  }
  const right: unknown = Reflect.get(Object(value), "right");
  return right === "changes" || right === null ? right : "details";
}

/** Where `panel` stands, given whether it has room beside the terminal. */
export function standing(
  { right, over }: PanelsState,
  panel: RightPanel,
  hasRoom: boolean,
): Standing {
  const isShown = right === panel && (hasRoom || over !== null);
  return { isShown, isFull: isShown && over === "full" };
}

/** One for the whole page, so that what is open stays open on the next agent. */
export function createPanels(storage: PanelsStorage): PanelsStore {
  let state: PanelsState = { right: parseRight(storage.read(PANELS_KEY)), over: null };
  const wakes = new Set<() => void>();
  const change = (next: PanelsState) => {
    if (next.right === state.right && next.over === state.over) return;
    if (next.right !== state.right) {
      storage.write(PANELS_KEY, JSON.stringify({ right: next.right }));
    }
    state = next;
    for (const wake of wakes) wake();
  };
  return {
    current: () => state,
    open: (right, hasRoom) => change({ right, over: hasRoom ? null : "asked" }),
    close: () => change({ right: null, over: null }),
    fill: () => change({ ...state, over: "full" }),
    uncover: () => change({ ...state, over: null }),
    watch(wake) {
      wakes.add(wake);
      return () => {
        wakes.delete(wake);
      };
    },
  };
}
