import { isButtonOrMove } from "./deliberate.ts";

export interface PressHold {
  /** Whether `data`, as xterm.js hands it over, is of a press kept from the program. */
  holdsBack(data: string): boolean;
  detach(): void;
}

/**
 * Keeps from a program that asked for the mouse the whole of a press that `onlyTakes` its terminal,
 * from the button going down to its release, whoever drives by then. Such a press names a cell of
 * the size the terminal is about to lose, so it could land on something else.
 */
export function holdPress(host: HTMLElement, onlyTakes: () => boolean): PressHold {
  let holds = false;
  const listening = new AbortController();
  const { signal } = listening;
  const down = ({ buttons }: MouseEvent) => {
    const isFirst = (buttons & (buttons - 1)) === 0;
    if (isFirst) holds = onlyTakes();
  };
  const endIfUp = ({ buttons }: MouseEvent) => {
    if (buttons === 0) holds = false;
  };
  host.addEventListener("mousedown", down, { capture: true, signal });
  // Not captured, so it runs once xterm.js, which listens on the document, has reported the release.
  window.addEventListener("mouseup", endIfUp, { signal });
  // A release may never come.
  window.addEventListener("mousemove", endIfUp, { capture: true, signal });
  return {
    holdsBack: (data) => holds && isButtonOrMove(data),
    detach: () => listening.abort(),
  };
}
