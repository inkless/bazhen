import type { Terminal } from "@xterm/xterm";
import type { GridSize } from "../client/terminal-stream.ts";
import { type Cell, isUnderTopWords, panned, watchedFont } from "./watching.ts";

/** How much of a grid that may be another view's this one shows. */
export interface Sight {
  /** Drawn in a smaller font than the view's own, for its columns to fit. */
  readonly scaled: boolean;
  /** Larger than the room even so: the view pans over it. */
  readonly clipped: boolean;
  /** Panned by the person, so no longer after the cursor. */
  readonly byHand: boolean;
  /** The cursor is at the top of what shows, where words float over a small window's terminal. */
  readonly high: boolean;
}

export const WHOLE: Sight = { scaled: false, clipped: false, byHand: false, high: false };

/** The strip xterm.js's fit keeps for its scrollbar, in px. */
const SCROLLBAR_PX = 14;
/** What shows beside the cursor once panned to it: the padding, at the grid's edges. */
const BESIDE_PX = 14;

const overflows = (box: HTMLElement) =>
  box.scrollWidth > box.clientWidth || box.scrollHeight > box.clientHeight;

/** What `host` has for a grid, inside the padding of the terminal's own element. */
function inside(host: HTMLElement, term: Terminal): Cell {
  if (term.element === undefined) return { width: 0, height: 0 };
  const style = getComputedStyle(term.element);
  const px = (name: string) => Number.parseFloat(style.getPropertyValue(name)) || 0;
  return {
    width: host.clientWidth - px("padding-left") - px("padding-right") - SCROLLBAR_PX,
    height: host.clientHeight - px("padding-top") - px("padding-bottom"),
  };
}

/** Fits a grid another view drives into `host`: a smaller font first, then panning. */
export function attachSight(
  host: HTMLElement,
  screen: HTMLElement,
  term: Terminal,
  ownFont: number,
  changed: (now: Sight) => void,
) {
  let font = ownFont;
  let watched: GridSize | null = null;
  let byHand = false;
  let last = WHOLE;
  /** A cell at each font size measured so far. */
  const cells = new Map<number, Cell>();
  /** The device pixels to one of the page's that they were rounded to. */
  let density = devicePixelRatio;

  const cell = (): Cell => {
    const { width, height } = screen.getBoundingClientRect();
    return { width: width / term.cols, height: height / term.rows };
  };
  /** Measured by drawing in it, as nothing else says how xterm.js rounds one. */
  const cellAt = (size: number): Cell => {
    const known = cells.get(size);
    if (known !== undefined) return known;
    if (term.options.fontSize !== size) term.options.fontSize = size;
    const measured = cell();
    if (measured.width > 0) cells.set(size, measured);
    return measured;
  };
  const pans = () => watched !== null && overflows(host);
  /** Where the person panned to, which the browser forgets of a box off the page. */
  let hand = { left: 0, top: 0 };
  const isLive = () => term.buffer.active.viewportY >= term.buffer.active.baseY;
  /** Whether it was, when last looked at: a resize brings a view back to live with no scroll. */
  let live = true;
  const isHigh = () => {
    if (watched === null || !live) return false;
    const y = screen.getBoundingClientRect().top - host.getBoundingClientRect().top;
    return isUnderTopWords(
      y + term.buffer.active.cursorY * cell().height,
      host.clientHeight,
      last.high,
    );
  };
  const look = () => {
    live = isLive();
    if (host.clientWidth === 0) return;
    const clipped = overflows(host);
    if (watched === null || !clipped) byHand = false;
    const now = { scaled: term.options.fontSize !== font, clipped, byHand, high: isHigh() };
    if (
      now.scaled === last.scaled &&
      now.clipped === last.clipped &&
      now.byHand === last.byHand &&
      now.high === last.high
    ) {
      return;
    }
    last = now;
    changed(now);
  };
  const toCursor = () => {
    look();
    const { cursorX, cursorY } = term.buffer.active;
    if (host.clientWidth === 0) return;
    if (watched === null || byHand || !last.clipped || !live) return;
    const { width, height } = cell();
    const grid = screen.getBoundingClientRect();
    const box = host.getBoundingClientRect();
    const x = grid.left - box.left + host.scrollLeft + Math.min(cursorX, term.cols - 1) * width;
    const y = grid.top - box.top + host.scrollTop + cursorY * height;
    const across = { at: host.scrollLeft, shows: host.clientWidth };
    const down = { at: host.scrollTop, shows: host.clientHeight };
    host.scrollLeft = panned(across, x - BESIDE_PX, x + width + BESIDE_PX);
    host.scrollTop = panned(down, y - BESIDE_PX, y + height + BESIDE_PX);
    look();
  };
  const draw = () => {
    const { width } = inside(host, term);
    // Off the page, where nothing can be measured.
    if (width <= 0) return;
    if (density !== devicePixelRatio) cells.clear();
    density = devicePixelRatio;
    const size = watched === null ? font : watchedFont(watched.cols, width, font, cellAt);
    if (term.options.fontSize !== size) term.options.fontSize = size;
    toCursor();
  };
  /** It fires for each line of output too, so this measures only as the view leaves live or is back. */
  const scrolled = () => {
    if (live !== isLive()) look();
  };
  const watches = [term.onWriteParsed(toCursor), term.onResize(toCursor), term.onScroll(scrolled)];
  const resized = new ResizeObserver(toCursor);
  resized.observe(screen);
  return {
    /** The grid is `grid`, another view's, or null once it is this one's own. */
    watch(grid: GridSize | null): void {
      watched = grid;
      draw();
    },
    /** The host's room changed. */
    draw,
    /**
     * The grid this view would drive, while it draws another's in a smaller font: measured in
     * its own, as that is what it draws in once it drives. Null while it draws in its own.
     */
    room(): GridSize | null {
      const own = cells.get(font);
      if (term.options.fontSize === font || own === undefined) return null;
      const { width, height } = inside(host, term);
      return { cols: Math.floor(width / own.width), rows: Math.floor(height / own.height) };
    },
    /** The view's own font is of `size` from its next draw on. */
    ownFont(size: number): void {
      font = size;
    },
    /** The font was replaced, so every cell is another size. */
    remeasure(): void {
      cells.clear();
      draw();
    },
    /** Whether the wheel and a swipe pan here: a view that drives never does. */
    pans,
    pannedByHand(): void {
      byHand = true;
      hand = { left: host.scrollLeft, top: host.scrollTop };
      look();
    },
    followCursor(): void {
      byHand = false;
      toCursor();
    },
    /** The host is back on the page. */
    shown(): void {
      draw();
      if (byHand) host.scrollTo(hand);
    },
    detach(): void {
      resized.disconnect();
      for (const watch of watches) watch.dispose();
    },
  };
}
