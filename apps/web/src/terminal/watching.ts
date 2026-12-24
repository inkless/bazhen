/** The smallest a watched grid's text is drawn, in px; one that still doesn't fit is panned. */
export const WATCHED_FONT_FLOOR_PX = 10;

export interface Cell {
  readonly width: number;
  readonly height: number;
}

/**
 * The font size that fits another view's `cols` into `width`: the view's own, `font`, or the
 * largest whole size under it that fits, down to the floor. `cellAt` measures a cell at a size,
 * as xterm.js rounds one to the device's pixels: it doesn't shrink in step with the font.
 */
export function watchedFont(
  cols: number,
  width: number,
  font: number,
  cellAt: (size: number) => Cell,
): number {
  let size = font;
  while (size > WATCHED_FONT_FLOOR_PX && cols * cellAt(size).width > width) size -= 1;
  return size;
}

/** How far down a small window's terminal the words floated at its top reach, in px. */
export const TOP_WORDS_PX = 56;

/**
 * Whether the cursor's line, `y` down a room `height` tall, would be under words at the top, which
 * then go to the foot. They come back only once the line is in the lower half, so that a program
 * drawing around the limit doesn't send them up and down.
 */
export const isUnderTopWords = (y: number, height: number, was: boolean): boolean =>
  y < (was ? height / 2 : TOP_WORDS_PX);

/** One axis of a box that shows part of what it holds. */
export interface Span {
  /** How far it is scrolled. */
  readonly at: number;
  /** How much of what it holds it shows. */
  readonly shows: number;
}

/** Where to scroll so that `from` to `to` shows, moving no further than that takes. */
export function panned({ at, shows }: Span, from: number, to: number): number {
  if (from < at || to - from > shows) return from;
  return Math.max(at, to - shows);
}
