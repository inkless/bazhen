/** How long a press counts for what the page does upon it, in milliseconds. */
const COUNTS_MS = 1_000;

/**
 * What the person pressed in a page, of which Electron says nothing where the page then opens an
 * address. A press is good for one: a page may open no more by itself, however often it tries.
 */
export function presses(now: () => number) {
  let last: number | null = null;
  return {
    pressed() {
      last = now();
    },
    /** Whether the person pressed something just now, which is used up by this. */
    take(): boolean {
      const counts = last !== null && now() - last < COUNTS_MS;
      last = null;
      return counts;
    },
  };
}
