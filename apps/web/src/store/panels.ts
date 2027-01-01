/** What can stand beside an agent's terminal. */
export type Panel = "details" | "changes" | "shells";

/** Where a panel stands: Details and Changes at the right alone, Shells in either. */
export type Place = "right" | "bottom";

/** What has a width of its own: each panel, and the column beside the text on a task's page. */
type Column = Panel | "task";

/** How wide each was made, in px; null for as wide as it is until someone does. */
export type PanelWidths = Readonly<Record<Column, number | null>>;

/** The least width each can have, in px. */
export const LEAST_WIDTH: Readonly<Record<Column, number>> = {
  details: 320,
  changes: 400,
  shells: 320,
  task: 280,
};

/** Where Shells stand, and how they stand at the bottom. */
export interface ShellsState {
  readonly place: Place;
  /** Whether they are open at the bottom; undefined until the person opens or closes them. */
  readonly isOpen: boolean | undefined;
  readonly height: number | null;
}

/** The panels of every agent and shell on this device. */
export interface PanelsState {
  /**
   * What is open at the right, kept on this device: null for nothing, undefined until the person
   * opens, closes or sizes one.
   */
  readonly right: Panel | null | undefined;
  /** Kept on this device too, as the widths are. */
  readonly shells: ShellsState;
  readonly widths: PanelWidths;
  /**
   * The open panel that may cover the terminal, for as long as the page stays where it is, and how:
   * at "full" size, or, as it was "asked" for with no room beside it, until there is. Null leaves
   * the terminal in view, so that what has no room isn't seen.
   */
  readonly over: { readonly panel: Panel; readonly how: "asked" | "full" } | null;
}

/** How a panel stands: whether it is there, and with the whole room, asked for or for want of any other. */
export interface Standing {
  readonly isShown: boolean;
  readonly isFull: boolean;
}

export interface PanelsStore {
  readonly current: () => PanelsState;
  /** Opens one in its place, in place of any there; with no room beside the terminal, over it. */
  readonly open: (panel: Panel, hasRoom: boolean) => void;
  readonly close: (panel: Panel) => void;
  /** Gives the open one the whole room. */
  readonly fill: (panel: Panel) => void;
  /** Makes the open one `px` wide, or high at the bottom, or null as it was at first. */
  readonly size: (panel: Panel, px: number | null) => void;
  /** Makes the column beside a task's text `px` wide, or null as it was at first. */
  readonly sizeTask: (px: number | null) => void;
  /** Moves Shells to `place`, open there. */
  readonly move: (place: Place, hasRoom: boolean) => void;
  /** Brings the terminal back in view: what is open goes beside it, or isn't seen without the room. */
  readonly uncover: () => void;
  /** Calls `wake` on each change, until the returned stop. */
  readonly watch: (wake: () => void) => () => void;
}

/** Where they are kept: the host's storage, of which this layer sees no more than this. */
interface PanelsStorage {
  readonly read: (key: string) => string | null;
  readonly write: (key: string, value: string) => void;
}

export const PANELS_KEY = "bazhen.panels";

/** Where the width of Details was kept before each panel had one. */
export const OLD_WIDTH_KEY = "bazhen.detailsWidth";

/** Where Shells' place was kept, and whether they were hidden, before it was one with the others. */
export const OLD_SHELLS_KEY = "bazhen.shells-dock";

type Kept = Pick<PanelsState, "right" | "shells" | "widths">;

/** What was stored under each key, or null for nothing. */
export interface Stored {
  readonly panels: string | null;
  readonly oldWidth?: string | null;
  readonly oldShells?: string | null;
}

/** A stored value, or null for one that can't be read. */
function read(stored: string | null | undefined): unknown {
  try {
    return JSON.parse(stored ?? "null");
  } catch {
    return null;
  }
}

const part = (of: unknown, name: string): unknown => Reflect.get(Object(of), name);

const sizeOf = (value: unknown, least: number): number | null =>
  Number.isInteger(value) && Number(value) >= least ? Number(value) : null;

const isPanel = (value: unknown): value is Panel =>
  value === "details" || value === "changes" || value === "shells";

/** Shells as they were kept by themselves: open, unless they were hidden. */
function oldShells(stored: string | null | undefined) {
  const old = read(stored);
  const hidden = part(old, "hidden");
  return {
    place: part(old, "position"),
    isOpen: typeof hidden === "boolean" ? !hidden : undefined,
  };
}

/** What stored values say, each by itself, of which any may be missing or unreadable. */
export function parseKept({ panels, oldWidth, oldShells: before }: Stored): Kept {
  const value = read(panels);
  const widths = part(value, "widths");
  const details = part(widths, "details");
  const right = part(value, "right");
  const kept = right === null || isPanel(right) ? right : undefined;
  const isOld = part(value, "shells") === undefined;
  const shells = isOld ? oldShells(before) : part(value, "shells");
  const place = part(shells, "place") === "right" ? "right" : "bottom";
  const isOpen = part(shells, "isOpen");
  // They stood beside what was open at the right, and now one of the two does.
  const wasRight = isOld && place === "right" && isOpen !== false;
  return {
    right: wasRight ? (kept ?? "shells") : kept,
    shells: {
      place,
      isOpen: typeof isOpen === "boolean" ? isOpen : undefined,
      height: sizeOf(part(shells, "height"), 1),
    },
    widths: {
      details: sizeOf(details === undefined ? read(oldWidth) : details, LEAST_WIDTH.details),
      changes: sizeOf(part(widths, "changes"), LEAST_WIDTH.changes),
      shells: sizeOf(part(widths, "shells"), LEAST_WIDTH.shells),
      task: sizeOf(part(widths, "task"), LEAST_WIDTH.task),
    },
  };
}

/** Whether `panel` is one that stands at the bottom now. */
export const isAtBottom = ({ shells }: Pick<PanelsState, "shells">, panel: Panel): boolean =>
  panel === "shells" && shells.place === "bottom";

/**
 * How `panel` stands, given whether it has room beside the terminal, and whether it is open until
 * the person has said.
 */
export function standing(
  state: Pick<PanelsState, "right" | "shells" | "over">,
  panel: Panel,
  { hasRoom, isUsual = false }: { hasRoom: boolean; isUsual?: boolean },
): Standing {
  const { right, shells, over } = state;
  const chosen = isAtBottom(state, panel)
    ? shells.isOpen
    : right === undefined
      ? undefined
      : right === panel;
  const how = over?.panel === panel ? over.how : null;
  const isShown = (chosen ?? isUsual) && (hasRoom || how !== null);
  return { isShown, isFull: isShown && (how === "full" || !hasRoom) };
}

/** Over the terminal, for want of room beside it. */
const coverIf = (panel: Panel, hasRoom: boolean): PanelsState["over"] =>
  hasRoom ? null : { panel, how: "asked" };

/** One for the whole page, so that what is open stays open on the next agent. */
export function createPanels(storage: PanelsStorage): PanelsStore {
  const kept = parseKept({
    panels: storage.read(PANELS_KEY),
    oldWidth: storage.read(OLD_WIDTH_KEY),
    oldShells: storage.read(OLD_SHELLS_KEY),
  });
  let state: PanelsState = { ...kept, over: null };
  let stored = JSON.stringify(kept);
  const wakes = new Set<() => void>();
  const change = (over: PanelsState["over"], next: Partial<Kept> = {}) => {
    const { right, shells, widths } = { ...state, ...next };
    const now = JSON.stringify({ right, shells, widths });
    const isSame = over?.panel === state.over?.panel && over?.how === state.over?.how;
    if (now === stored && isSame) return;
    if (now !== stored) storage.write(PANELS_KEY, now);
    stored = now;
    state = { right, shells, widths, over };
    for (const wake of wakes) wake();
  };
  /** What opening `panel` in its place comes to. */
  const opened = (panel: Panel): Partial<Kept> =>
    isAtBottom(state, panel) ? { shells: { ...state.shells, isOpen: true } } : { right: panel };
  return {
    current: () => state,
    open: (panel, hasRoom) => change(coverIf(panel, hasRoom), opened(panel)),
    close: (panel) =>
      change(
        null,
        isAtBottom(state, panel) ? { shells: { ...state.shells, isOpen: false } } : { right: null },
      ),
    fill: (panel) => change({ panel, how: "full" }, opened(panel)),
    size: (panel, px) =>
      change(
        state.over,
        isAtBottom(state, panel)
          ? { shells: { ...state.shells, isOpen: true, height: px } }
          : { right: panel, widths: { ...state.widths, [panel]: px } },
      ),
    sizeTask: (px) => change(state.over, { widths: { ...state.widths, task: px } }),
    move: (place, hasRoom) =>
      change(coverIf("shells", hasRoom), {
        shells: { ...state.shells, place, isOpen: true },
        right: place === "right" ? "shells" : null,
      }),
    uncover: () => change(null),
    watch(wake) {
      wakes.add(wake);
      return () => {
        wakes.delete(wake);
      };
    },
  };
}
