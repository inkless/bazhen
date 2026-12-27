/** How often a connection the person waits on is tried, for the first `OFTEN_FOR_MS`. */
export const OFTEN_MS = 1_000;
export const OFTEN_FOR_MS = 30_000;
/** The most a wait is lengthened by chance, so connections lost together don't all try together. */
export const RETRY_JITTER_MS = 250;

/** The waits between a connection's tries. */
export interface Retry {
  /** How long to wait at `now` before the next try. */
  wait(now: number, how: { often: boolean; last: number }): number;
  /** Starts over, as once the connection held or the daemon may be back. */
  reset(): void;
}

/**
 * Waits `first`, then twice as long after each try, each a little longer by `random`. A daemon that refuses one try may take the
 * next, so while `often` says so no wait of the first `OFTEN_FOR_MS` is past `OFTEN_MS`; after
 * that they grow to `last`.
 */
export function createRetry(first: number, random: () => number): Retry {
  let next = first;
  let since: number | null = null;
  return {
    wait(now, { often, last }) {
      since ??= now;
      const most = often && now - since < OFTEN_FOR_MS ? OFTEN_MS : last;
      const wait = Math.min(next, most);
      next = wait * 2;
      return wait + random() * RETRY_JITTER_MS;
    },
    reset() {
      next = first;
      since = null;
    },
  };
}
