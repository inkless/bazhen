export interface DockState {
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

/** Each agent's picks among its shells, kept for the page's life. */
export interface DockStore {
  readonly current: () => DockState;
  /** Picks a shell of an agent's, or none of them for null. */
  readonly pick: (agentId: string, shellId: string | null) => void;
  /** Picks a shell that may not be listed yet, or sit in a hidden dock: its room sees it shown. */
  readonly await: (shell: AwaitedShell) => void;
  /** Says the awaited shell is shown, or has been seen to. */
  readonly settle: () => void;
  /** Calls `wake` on each change, until the returned stop. */
  readonly watch: (wake: () => void) => () => void;
}

/** The latest and the one before it, which shows until the latest is listed and once it closes. */
const KEPT_PICKS = 2;

export function createDock(): DockStore {
  let state: DockState = {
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
