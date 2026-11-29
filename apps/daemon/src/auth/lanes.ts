/**
 * The lanes the peer reader runs in: readings, and pins apart from them, so connections that are
 * only opened never take a reading's turn. This module names no binary, so it can be tested alone.
 */

/** The most readings at once; more wait their turn rather than each starting a process. */
export const MAX_READING = 8;
/**
 * The most connectors pinned at once (`noteAccepted`), in a lane of their own, so connections
 * that are only opened never take a reading's turn. More wait theirs, which counts against the
 * time the reader allows a pin after the accept (`bazhen_peer::PIN_WITHIN`, 500 ms).
 */
export const MAX_PINNING = 32;
/**
 * The most pins waiting for a turn. One more is late at once, and its connection's caller is told
 * to try again: under a flood, a pin would wait past `PIN_WITHIN` anyway.
 */
export const MAX_PINS_WAITING = 64;

/** Jobs run at most `max` at once; more wait their turn, at most `maxWaiting` of them. */
export interface Lane {
  /** `job`'s answer, once it has had its turn; `late` instead when that took past `waitMs`. */
  readonly run: <T>(job: () => Promise<T>, late: T, waitMs?: number) => Promise<T>;
  /** Whether a job given it now runs or waits its turn, and isn't one past `maxWaiting`. */
  readonly admits: () => boolean;
}

export function lane(max: number, maxWaiting = Infinity): Lane {
  let running = 0;
  const queued: (() => void)[] = [];
  return {
    run: async (job, late, waitMs = Infinity) => {
      // A waiter woken below joins `running` a turn after the job before it leaves, so a lane
      // may run `max + 1` for that moment, as it always has.
      if (running >= max) {
        const turn = await new Promise<boolean>((resolve) => {
          const next = () => {
            clearTimeout(timer);
            resolve(true);
          };
          queued.push(next);
          const timer =
            waitMs === Infinity
              ? undefined
              : setTimeout(() => {
                  const at = queued.indexOf(next);
                  if (at !== -1) queued.splice(at, 1);
                  resolve(false);
                }, waitMs);
        });
        if (!turn) return late;
      }
      running += 1;
      try {
        return await job();
      } finally {
        running -= 1;
        queued.shift()?.();
      }
    },
    admits: () => running < max || queued.length < maxWaiting,
  };
}

/** The readings' lane. */
export const turns = lane(MAX_READING);
/** The pins' lane, apart from the readings', so a pin never waits on a reading or holds one up. */
export const pinTurns = lane(MAX_PINNING, MAX_PINS_WAITING);
