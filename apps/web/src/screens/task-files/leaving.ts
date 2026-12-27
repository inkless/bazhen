/** How long after the browser tells of the block the frame may take to load again: about 1 ms. */
const MOST_TO_LOAD_MS = 100;
/** How long the frame may take to be as it was after a step back: a few milliseconds. */
const MOST_TO_UNDO_MS = 300;

/** What a frame's page tells of itself, and the way on from it. */
export type Leaving = {
  /** The frame has loaded a page: its own, or what the browser put in its place. */
  readonly onLoad: () => void;
  /** The app has moved through its history, or added to it. */
  readonly onMove: () => void;
  /**
   * Calls `goOn` once the history is as it was before the click the browser blocked, and tells it
   * whether the browser had emptied the frame.
   */
  readonly leave: (goOn: (wasEmptied: boolean) => void) => void;
  /** Calls nothing any more. */
  readonly stop: () => void;
};

/**
 * Watches the frames of a page whose clicks the browser blocks. Chromium puts an empty page in the
 * frame's place then, as a step of `history`: going on from there, Back would seem to do nothing once.
 * So that step is taken back first. Firefox and Safari add none, and one step too many would take the
 * person off the page.
 *
 * What tells is that the history's length changed between two loads of the frame. A jump within the
 * page changes it too, but Safari loads the frame for each, and Firefox never loads it again. The
 * length stays the same at the browser's limit, or after going back, so a browser seen to add a step
 * is known to from then on. Chromium may tell of the block just before it loads the frame again, so
 * that is waited for.
 */
export function leavingBy(history: Pick<History, "length" | "back">): () => Leaving {
  let doesAdd = false;
  return () => {
    /** The history's length as the frame last loaded or the app moved. */
    let length: number | undefined;
    let hasLoadedAgain = false;
    let hasChanged = false;
    /** What the frame's next load is waited for to do, while a click is on its way. */
    let next: (() => void) | undefined;
    let timer: ReturnType<typeof setTimeout> | undefined;
    const stop = () => {
      clearTimeout(timer);
      next = undefined;
    };
    /** Does `then` at the frame's next load, or `late` once `ms` have gone by without one. */
    const atNextLoad = (then: () => void, late: () => void, ms: number) => {
      stop();
      next = then;
      timer = setTimeout(late, ms);
    };
    return {
      onLoad: () => {
        hasLoadedAgain = length !== undefined;
        hasChanged = hasLoadedAgain && history.length !== length;
        length = history.length;
        next?.();
      },
      onMove: () => {
        if (length === undefined || next !== undefined) return;
        length = history.length;
        hasChanged = false;
      },
      leave: (goOn) => {
        if (next !== undefined) return;
        const go = (wasEmptied: boolean) => {
          stop();
          hasLoadedAgain = false;
          hasChanged = false;
          goOn(wasEmptied);
        };
        const undo = () => {
          if (!hasChanged && !(doesAdd && hasLoadedAgain)) {
            go(false);
            return;
          }
          const undone = () => {
            doesAdd = true;
            go(true);
          };
          atNextLoad(undone, () => go(true), MOST_TO_UNDO_MS);
          history.back();
        };
        if (hasLoadedAgain) undo();
        else atNextLoad(undo, () => go(false), MOST_TO_LOAD_MS);
      },
      stop,
    };
  };
}
