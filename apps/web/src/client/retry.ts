/** How often a connection the person looks at is tried, for the first `OFTEN_FOR_MS`. */
export const OFTEN_MS = 1_000;
export const OFTEN_FOR_MS = 30_000;
/** The same after that, for the first `SEEN_FOR_MS`. */
export const SEEN_MS = 4_000;
export const SEEN_FOR_MS = 300_000;
/** The longest wait of all: Bazhen is gone for long, or nobody looks. */
export const LAST_RETRY_MS = 30_000;
/** The most a wait is lengthened by chance, so connections lost together don't all try together. */
export const RETRY_JITTER_MS = 250;

/** The waits between a connection's tries. */
export interface Retry {
  /** A try begins at `now`. */
  began(now: number): void;
  /** The try opened, so the daemon is there: what is lost from here on is lost anew. */
  opened(): void;
  /** How long to wait at `now` before the next try, `seen` while the person looks. */
  wait(now: number, seen: boolean): number;
  /** Starts over, as once the connection held or the daemon may be back. */
  reset(): void;
}

/** The longest wait while the person looks, once the daemon is `gone` for so long. */
function mostSeen(gone: number): number {
  if (gone < OFTEN_FOR_MS) return OFTEN_MS;
  return gone < SEEN_FOR_MS ? SEEN_MS : LAST_RETRY_MS;
}

/**
 * Waits `first`, then twice as long after each try, up to `LAST_RETRY_MS`, each a little longer by
 * `random`. While the person looks the waits stay short for some minutes, so the page is right
 * again within 5 s of the daemon being back, however often it went. A try's own time counts as
 * waiting, as one with no answer takes seconds.
 */
export function createRetry(first: number, random: () => number): Retry {
  let next = first;
  let since: number | null = null;
  let begun: number | null = null;
  return {
    began(now) {
      begun = now;
    },
    opened() {
      begun = since = null;
    },
    wait(now, seen) {
      since ??= now;
      const wait = Math.min(next, seen ? mostSeen(now - since) : LAST_RETRY_MS);
      next = wait * 2;
      const spent = begun === null ? 0 : Math.max(0, now - begun);
      return Math.max(0, wait - spent) + random() * RETRY_JITTER_MS;
    },
    reset() {
      next = first;
      begun = since = null;
    },
  };
}
