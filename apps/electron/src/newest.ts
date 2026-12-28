/** How long the window rests after each piece of news. */
const REST_MS = 100;
/** What no page of Bazhen's comes near to say in a second. */
export const FLOOD = 200;

export interface Clock {
  /** The time, in milliseconds. */
  now(): number;
  after(ms: number, run: () => void): void;
}

/**
 * Takes what a page says again and again, as its title. The first is handed on at once, and then
 * only the newest, ten times a second at most. `floods` hears of a page that says it so often that
 * it does nothing else.
 */
export function newest<T>(clock: Clock, hands: (news: T) => void, floods: () => void) {
  let waiting: { readonly news: T } | null = null;
  let isResting = false;
  let since = Number.NEGATIVE_INFINITY;
  let count = 0;

  const hand = (news: T) => {
    hands(news);
    isResting = true;
    clock.after(REST_MS, () => {
      isResting = false;
      const next = waiting;
      waiting = null;
      if (next !== null) hand(next.news);
    });
  };
  return (news: T) => {
    if (clock.now() - since >= 1_000) {
      since = clock.now();
      count = 0;
    }
    count += 1;
    if (isResting) waiting = { news };
    else hand(news);
    if (count === FLOOD) floods();
  };
}
