/**
 * How long each load of the frame is waited for. It comes in well under a second even on a busy
 * computer; this is for one that never comes, so that the click still leads somewhere.
 */
const MOST_TO_LOAD_MS = 3000;
/** How long a step back may take to bring anything into the frame it left empty. */
const MOST_TO_RETURN_MS = 300;
/** How long after the browser emptied the frame it may take to tell what for. */
const MOST_TO_TELL_MS = 100;

/** How a click left the page: as it was, or emptied by the browser and brought back by a step, or not. */
export type Left = "whole" | "back" | "empty";

/** What a frame's page tells of itself, and the way on from it. */
export type Leaving = {
  /** The frame has loaded its own page, or where it `isEmpty` what the browser put in its place. */
  readonly onLoad: (isEmpty: boolean) => void;
  /** The person has gone elsewhere meanwhile: a click still on its way leads nowhere. */
  readonly onMove: () => void;
  /**
   * Calls `goOn` once the history is as it was before the click the browser blocked, and tells it how
   * that left the page. One more click meanwhile changes nothing. `isEmpty` looks whether the frame has
   * no page in it now.
   */
  readonly leave: (goOn: (left: Left) => void, isEmpty: () => boolean) => void;
  /** Calls nothing any more. */
  readonly stop: () => void;
};

export type LeavingFrom = {
  readonly history: Pick<History, "back">;
  /** Whether the browser puts something there, which is waited for. */
  readonly doesEmpty: boolean;
  /** The frame was emptied, and no click tells why. */
  readonly onEmptied: () => void;
};

/**
 * Watches a frame whose clicks the browser blocks. Chromium puts an empty page in the frame's place
 * then, as a step of `history`: going on from there, Back would seem to do nothing once, and the page
 * would be gone. So that step is taken back first. Firefox and Safari leave the page as it is and add
 * none, and one step too many would take the person off the page.
 *
 * So a step is only ever taken back from a frame seen to be empty. The history's length can't tell: it
 * stays the same at the browser's limit, and after going back.
 */
export function leavingFrom({ history, doesEmpty, onEmptied }: LeavingFrom): Leaving {
  /** What is done at the frame's next load, while a click is on its way. */
  let next: (() => void) | undefined;
  let timer: ReturnType<typeof setTimeout> | undefined;
  /** Whether the frame's last load was of what the browser put there. */
  let isEmptied = false;
  const stop = () => {
    clearTimeout(timer);
    next = undefined;
  };
  return {
    onLoad: (isNowEmpty) => {
      isEmptied = isNowEmpty;
      if (next !== undefined) next();
      else if (isEmptied) {
        clearTimeout(timer);
        timer = setTimeout(onEmptied, MOST_TO_TELL_MS);
      }
    },
    onMove: () => {
      if (next !== undefined) stop();
    },
    leave: (goOn, isEmpty) => {
      if (next !== undefined) return;
      const go = (left: Left) => {
        stop();
        goOn(left);
      };
      const undo = () => {
        stop();
        next = () => go(isEmptied ? "empty" : "back");
        // Chromium may leave a page that was sent to a place in itself empty, and say nothing of it.
        timer = setTimeout(() => {
          if (isEmpty()) go("empty");
          else timer = setTimeout(() => go(isEmptied ? "empty" : "back"), MOST_TO_LOAD_MS);
        }, MOST_TO_RETURN_MS);
        history.back();
      };
      stop();
      if (isEmptied) undo();
      else if (doesEmpty) {
        // The page's own load may come first, of a click before it was whole.
        next = () => {
          if (isEmptied) undo();
        };
        timer = setTimeout(() => go("whole"), MOST_TO_LOAD_MS);
      } else go("whole");
    },
    stop,
  };
}
