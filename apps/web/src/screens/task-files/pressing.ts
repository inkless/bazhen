/** How long a step back is waited for: past this none is taken, as one too many leaves the page. */
const MOST_TO_RETURN_MS = 1000;

/** Sees presses on the app's links in a page by the frames they go to. */
export type Pressing = {
  /** Which of those frames in `page` the browser has emptied, in their order, at the time `now`. */
  readonly look: (page: unknown, areEmpty: readonly boolean[], now: number) => void;
};

export type PressingIn = {
  readonly history: Pick<History, "back">;
  readonly onPress: (at: number) => void;
  readonly onStuck: () => void;
  /** Whether the person may have acted in the page just now. */
  readonly isActive: () => boolean;
};

/**
 * Chromium blocks a link that has a frame go to an address, empties that frame, and adds a step to
 * `history`. So an emptied frame is a press on its link: that is told once, and the step taken back,
 * which fills the frame again. Two quick presses empty two and add two steps, taken back one by one.
 *
 * A second press on one that is still empty adds a step that shows in nothing, as a key held down can:
 * then the frame stays empty, and `onStuck` is told once. The page has to be drawn anew then, with
 * other names, as Chromium has a frame of the same name go where the one before was.
 *
 * A step taken back stays ahead in the history, and the browser's Forward presses its link again, which
 * nobody asked for. That it is no press shows only by the person having acted elsewhere: one too many
 * is told rather than one too few.
 *
 * No event tells the app of it, so it looks. Nothing is told of a page before all in it were once seen
 * full: they are there before they are filled, also as the browser loads the page again.
 */
export function pressingIn({ history, onPress, onStuck, isActive }: PressingIn): Pressing {
  let isReady = false;
  let of: unknown;
  /** The link that the step ahead in the history is of. */
  let ahead: number | null = null;
  let known: ReadonlySet<number> = new Set();
  /** Since when a step back is on its way. */
  let since: number | null = null;
  return {
    look: (page, areEmpty, now) => {
      if (page !== of) {
        of = page;
        isReady = false;
        known = new Set();
        since = null;
      }
      const empty = new Set(areEmpty.flatMap((isEmpty, at) => (isEmpty ? [at] : [])));
      isReady ||= empty.size === 0;
      if (!isReady) return;
      const before = known;
      known = empty;
      if ([...before].some((at) => !empty.has(at))) since = null;
      if (empty.size > 0 && since === null) {
        since = now;
        history.back();
      } else if (since !== null && now - since > MOST_TO_RETURN_MS) {
        isReady = false;
        since = null;
        onStuck();
      }
      for (const at of empty) {
        if (before.has(at)) continue;
        const isForward = at === ahead && before.size === 0 && !isActive();
        if (before.size === 0) ahead = at;
        if (!isForward) onPress(at);
      }
    },
  };
}
