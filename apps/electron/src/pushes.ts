/** Within this of coming up, a page the person leaves counts as one they didn't want. */
const SOON_MS = 10_000;
/** For how long such a page can't come up again. */
const REST_MS = 60_000;

/**
 * When a page may come up by itself, over what the person sees. That is a click on one of its
 * notifications, as far as the app can tell, and a page can do as if there was one.
 */
export function pushes(now: () => number) {
  let cameAt = Number.NEGATIVE_INFINITY;
  let restsUntil = Number.NEGATIVE_INFINITY;
  return {
    /** Whether it may come up now, which it then does. */
    take(): boolean {
      const at = now();
      if (at < restsUntil || at - cameAt < SOON_MS) return false;
      cameAt = at;
      return true;
    },
    /** The person went on to another page, or to another program. */
    left() {
      const at = now();
      if (at - cameAt < SOON_MS) restsUntil = at + REST_MS;
    },
  };
}
export type Pushes = ReturnType<typeof pushes>;
