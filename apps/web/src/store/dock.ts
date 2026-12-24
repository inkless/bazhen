/** Where an agent's shells dock sits, and whether it shows, for every agent on this device. */
export interface DockLayout {
  readonly position: "bottom" | "right";
  readonly expanded: boolean;
  /** Null until the person chooses, which leaves it to the window's size. */
  readonly hidden: boolean | null;
}

export interface DockState {
  readonly layout: DockLayout;
  /** The shells last picked beside each agent, by its id, the latest first. */
  readonly picks: ReadonlyMap<string, readonly string[]>;
  readonly awaited: AwaitedShell | null;
}

/** A shell just picked to be shown, until its agent's room has listed it. */
export interface AwaitedShell {
  readonly agentId: string;
  readonly shellId: string;
  /** The person's presses as they asked for it: any since means they have gone on. */
  readonly since: number;
}

/** The dock's layout, kept on this device, and each agent's picks, kept for the page's life. */
export interface DockStore {
  readonly current: () => DockState;
  readonly arrange: (change: Partial<DockLayout>) => void;
  /** Picks a shell of an agent's, or none of them for null. */
  readonly pick: (agentId: string, shellId: string | null) => void;
  /** Picks a shell that may not be listed yet, or sit in a hidden dock: its room sees it shown. */
  readonly await: (shell: AwaitedShell) => void;
  /** Says the awaited shell is shown, or has been seen to. */
  readonly settle: () => void;
  /** Calls `wake` on each change, until the returned stop. */
  readonly watch: (wake: () => void) => () => void;
}

/** Where the layout is kept: the host's storage, of which this layer sees no more than this. */
interface LayoutStorage {
  readonly read: (key: string) => string | null;
  readonly write: (key: string, value: string) => void;
}

export const DOCK_KEY = "bazhen.shells-dock";

/** The latest and the one before it, which shows until the latest is listed and once it closes. */
const KEPT_PICKS = 2;

/** A stored layout, with the default for each part it can't read. */
export function parseLayout(stored: string | null): DockLayout {
  let value: unknown = null;
  try {
    value = JSON.parse(stored ?? "null");
  } catch {
    // The default for all of it.
  }
  const part = (name: string): unknown => Reflect.get(Object(value), name);
  const hidden = part("hidden");
  return {
    position: part("position") === "right" ? "right" : "bottom",
    expanded: part("expanded") === true,
    hidden: typeof hidden === "boolean" ? hidden : null,
  };
}

/** One for the whole page, so every agent's dock sits where the person last put one. */
export function createDock(storage: LayoutStorage): DockStore {
  let state: DockState = {
    layout: parseLayout(storage.read(DOCK_KEY)),
    picks: new Map(),
    awaited: null,
  };
  const wakes = new Set<() => void>();
  const change = (next: Partial<DockState>) => {
    state = { ...state, ...next };
    for (const wake of wakes) wake();
  };
  const pick = (agentId: string, shellId: string | null) => {
    const before = (state.picks.get(agentId) ?? []).filter((id) => id !== shellId);
    const now = shellId === null ? [] : [shellId, ...before].slice(0, KEPT_PICKS);
    change({ picks: new Map(state.picks).set(agentId, now) });
  };
  return {
    current: () => state,
    arrange(part) {
      const layout = { ...state.layout, ...part };
      storage.write(DOCK_KEY, JSON.stringify(layout));
      change({ layout });
    },
    pick,
    await(awaited) {
      pick(awaited.agentId, awaited.shellId);
      change({ awaited });
    },
    settle: () => change({ awaited: null }),
    watch(wake) {
      wakes.add(wake);
      return () => {
        wakes.delete(wake);
      };
    },
  };
}
