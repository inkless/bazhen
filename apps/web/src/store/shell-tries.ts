/** What of a shell's row an action on it is expected to change. */
export interface SeenAt {
  readonly state: string;
  readonly generation: number;
}

/** An action on a shell: on its way while `flying`, else one that waits for the row to change. */
export interface ShellTry {
  readonly flying: boolean;
  readonly seen: SeenAt;
}

/** The actions on shells, by id: the same map until one changes. */
export interface ShellTries {
  readonly current: () => ReadonlyMap<string, ShellTry>;
  /** Takes `id` for one action on the shell as `seen`; false while another is on its way. */
  readonly take: (id: string, seen: SeenAt) => boolean;
  /** The action is over, and the row is yet to show what came of it. */
  readonly land: (id: string) => void;
  /** The action was refused, so it may be asked again. */
  readonly drop: (id: string) => void;
  /** Calls `wake` on each change, until the returned stop. */
  readonly watch: (wake: () => void) => () => void;
}

/** One for the whole page, so a shell drawn in two places takes one action between them. */
export function createShellTries(): ShellTries {
  let tries: ReadonlyMap<string, ShellTry> = new Map();
  const wakes = new Set<() => void>();
  const change = (next: ReadonlyMap<string, ShellTry>) => {
    tries = next;
    for (const wake of wakes) wake();
  };
  return {
    current: () => tries,
    take(id, { state, generation }) {
      if (tries.get(id)?.flying) return false;
      change(new Map(tries).set(id, { flying: true, seen: { state, generation } }));
      return true;
    },
    land(id) {
      const taken = tries.get(id);
      if (taken !== undefined) change(new Map(tries).set(id, { ...taken, flying: false }));
    },
    drop(id) {
      change(new Map([...tries].filter(([kept]) => kept !== id)));
    },
    watch(wake) {
      wakes.add(wake);
      return () => {
        wakes.delete(wake);
      };
    },
  };
}
