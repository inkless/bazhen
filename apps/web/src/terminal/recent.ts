/** How many hidden terminals keep their stream and their buffer. */
export const RECENT_KEPT = 3;
/** How long a hidden one does. After that, showing it again draws the holder's snapshot. */
export const RECENT_FOR_MS = 5 * 60_000;

interface Timers {
  setTimeout(run: () => void, ms: number): number;
  clearTimeout(timer: number): void;
}

/** What was last shown, to be shown again as it is: the last few, each for a while. */
export interface Recent<T> {
  /** Holds an item just hidden. */
  readonly keep: (key: string, item: T) => void;
  /** Closes what is held under any key `stale` picks. */
  readonly dropWhere: (stale: (key: string) => boolean) => void;
  /** Closes the oldest past the limit. */
  readonly trim: () => void;
  /** Hands back an item to be shown, if it is still held. */
  readonly take: (key: string) => T | undefined;
  /** Closes an item, if it is held. */
  readonly drop: (key: string) => void;
}

export function holdRecent<T extends { close(): void }>(timers: Timers): Recent<T> {
  /** Oldest first. */
  const held = new Map<string, { item: T; timer: number }>();
  const take = (key: string) => {
    const found = held.get(key);
    if (found === undefined) return undefined;
    timers.clearTimeout(found.timer);
    held.delete(key);
    return found.item;
  };
  const drop = (key: string) => take(key)?.close();
  return {
    keep(key, item) {
      drop(key);
      held.set(key, { item, timer: timers.setTimeout(() => drop(key), RECENT_FOR_MS) });
    },
    trim() {
      for (const oldest of held.keys()) {
        if (held.size <= RECENT_KEPT) break;
        drop(oldest);
      }
    },
    dropWhere(stale) {
      for (const key of held.keys()) if (stale(key)) drop(key);
    },
    take,
    drop,
  };
}
