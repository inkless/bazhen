/** When this page asked the daemon to close each shell, by id: the same map until one changes. */
export interface CloseTimes {
  readonly current: () => ReadonlyMap<string, number>;
  /** Keeps `at` as when `id`'s close was sent, for the `forMs` it means anything. */
  readonly keep: (id: string, at: number, forMs: number) => void;
  /** Forgets `id`'s close, as when it is refused. */
  readonly forget: (id: string) => void;
  /** Calls `wake` on each change, until the returned stop. */
  readonly watch: (wake: () => void) => () => void;
}

/** One for the whole page, so every place that draws a shell counts its close from one time. */
export function createCloseTimes(): CloseTimes {
  let times: ReadonlyMap<string, number> = new Map();
  const timers = new Map<string, ReturnType<typeof setTimeout>>();
  const wakes = new Set<() => void>();
  const change = (next: ReadonlyMap<string, number>) => {
    times = next;
    for (const wake of wakes) wake();
  };
  const forget = (id: string) => {
    clearTimeout(timers.get(id));
    timers.delete(id);
    change(new Map([...times].filter(([kept]) => kept !== id)));
  };
  return {
    current: () => times,
    keep(id, at, forMs) {
      clearTimeout(timers.get(id));
      timers.set(
        id,
        setTimeout(() => forget(id), forMs),
      );
      change(new Map(times).set(id, at));
    },
    forget,
    watch(wake) {
      wakes.add(wake);
      return () => {
        wakes.delete(wake);
      };
    },
  };
}
