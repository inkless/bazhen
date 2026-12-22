import type { Terminal } from "@xterm/xterm";

/** What the placement reads of a terminal: its grid, its cursor and its input. */
export interface CursorInput {
  readonly cols: number;
  readonly rows: number;
  readonly textarea: { readonly style: { top: string; left: string } } | undefined;
  readonly buffer: { readonly active: { readonly cursorX: number; readonly cursorY: number } };
}

/** The element xterm.js draws the grid in, a cell being its box over the grid. */
export interface ScreenBox {
  getBoundingClientRect(): { width: number; height: number };
}

/** Puts the terminal's input on the cursor's cell. */
export function placeInputAtCursor(term: CursorInput, screen: ScreenBox): void {
  const input = term.textarea;
  if (input === undefined) return;
  const { width, height } = screen.getBoundingClientRect();
  const { cursorX, cursorY } = term.buffer.active;
  input.style.top = `${cursorY * (height / term.rows)}px`;
  input.style.left = `${Math.min(cursorX, term.cols - 1) * (width / term.cols)}px`;
}

/** Calls `changed` each time `element` changes size, until the returned stop. */
export function watchSize(element: Element, changed: () => void): () => void {
  const observer = new ResizeObserver(changed);
  observer.observe(element);
  return () => observer.disconnect();
}

/**
 * Keeps xterm.js's input on the cursor through a resize. xterm.js 6.0.0 moves it only when the
 * cursor moves, so a grid that shrinks under the cursor leaves it rows below the screen, where the
 * host scrolls to it and hides the screen's top. On each resize, since one can grow and shrink the
 * grid within a frame and leave the screen its size; and on the screen's resize too, since xterm.js
 * sizes the screen late for a terminal out of view. Remove once an @xterm/xterm release includes
 * xtermjs/xterm.js 5302e62c9, which fixes it there.
 */
export function keepInputAtCursor<S extends ScreenBox>(
  term: CursorInput & Pick<Terminal, "onResize">,
  screen: S,
  watch: (screen: S, changed: () => void) => () => void,
): () => void {
  const place = () => placeInputAtCursor(term, screen);
  const resized = term.onResize(place);
  const unwatch = watch(screen, place);
  return () => {
    resized.dispose();
    unwatch();
  };
}
