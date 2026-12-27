import { isButtonOrMove } from "./deliberate.ts";

export interface PressHold {
  /** Whether `data`, as xterm.js hands it over, is of a press kept from the program. */
  holdsBack(data: string): boolean;
  detach(): void;
}

/**
 * Keeps from a program that asked for the mouse the whole of a press that `onlyTakes` it for the view,
 * from the button going down to its release, whoever drives by then. Such a press names a cell of
 * the size the terminal is about to lose, so it could land on something else; or it opens a link, which
 * the program might open too. `released` is called once a press the program would have heard of is over, whichever button it was.
 */
export function holdPress(
  host: HTMLElement,
  onlyTakes: (press: MouseEvent) => boolean,
  released: () => void,
): PressHold {
  let holds = false;
  let heldBack = false;
  const listening = new AbortController();
  const { signal } = listening;
  const down = (press: MouseEvent) => {
    const { buttons } = press;
    const isFirst = (buttons & (buttons - 1)) === 0;
    if (!isFirst) return;
    holds = onlyTakes(press);
    heldBack = false;
  };
  const endIfUp = ({ buttons }: MouseEvent) => {
    if (!holds || buttons !== 0) return;
    holds = false;
    if (heldBack) released();
  };
  host.addEventListener("mousedown", down, { capture: true, signal });
  // Not captured, so it runs once xterm.js, which listens on the document, has reported the release.
  window.addEventListener("mouseup", endIfUp, { signal });
  // A release may never come.
  window.addEventListener("mousemove", endIfUp, { capture: true, signal });
  return {
    holdsBack(data) {
      if (!holds || !isButtonOrMove(data)) return false;
      heldBack = true;
      return true;
    },
    detach: () => listening.abort(),
  };
}
