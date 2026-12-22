import {
  type FocusEvent,
  type KeyboardEvent,
  type UIEvent,
  useCallback,
  useLayoutEffect,
  useRef,
} from "react";
import { scrollPaneIn } from "../../shell/ScrollPane.tsx";
import type { NeedRow } from "../../subjects/needs-you.ts";

/** How long a row ignores an answer nobody can have meant for it: as long as a double click may take. */
export const SETTLE_MS = 500;

const idOf = (element: Element) =>
  element.closest("[data-need]")?.getAttribute("data-need") ?? undefined;

/** The rows of `now` that may be where another was: all from the first place it differs. */
function movedRows(before: readonly string[], now: readonly string[]) {
  const first = now.findIndex((id, at) => before[at] !== id);
  return first < 0 ? [] : now.slice(first);
}

/** Moves focus from row `left` to the one that followed it, else the one before, else the pane. */
function refocus(
  screen: HTMLElement,
  left: string,
  before: readonly string[],
  now: readonly string[],
) {
  const at = before.indexOf(left);
  const stays = (id: string) => now.includes(id);
  const next = before.slice(at + 1).find(stays) ?? before.slice(0, at).findLast(stays);
  const rows = [...screen.querySelectorAll<HTMLElement>("[data-need]")];
  (rows.find((row) => idOf(row) === next) ?? scrollPaneIn(screen))?.focus();
}

/**
 * Keeps focus on the screen as the row holding it leaves `open`: it goes to the row that followed,
 * else to the one before, else to the scroll pane. Focus that has gone elsewhere is left there.
 * `screen` goes on the screen's element. `open` is undefined until the list has loaded.
 *
 * A key of `acting` pressed twice could so act on a row the person hasn't read, if the first press
 * closed the row before it. So the row given focus gets none of them until `SETTLE_MS` have passed
 * since it was, or since the last one it didn't get, or until another key is pressed.
 *
 * A second click could likewise land on a row that has just moved under the pointer, as the list
 * changed or its pane scrolled with it. `early` says whether a click or tap on row `id` comes
 * within `SETTLE_MS` of that, or of the last one it said so of. The two waits restart apart.
 */
export function useKeptFocus(open: readonly NeedRow[] | undefined, acting: ReadonlySet<string>) {
  const screen = useRef<HTMLElement>(null);
  const held = useRef<string>(undefined);
  const drawn = useRef<readonly string[]>(undefined);
  const settling = useRef<number>(undefined);
  const moved = useRef<ReadonlySet<string>>(new Set());
  const movedAt = useRef(-Infinity);
  // Where the pane was last seen scrolled to, so a draw that scrolls it is known.
  const scrolled = useRef(0);

  useLayoutEffect(() => {
    if (open === undefined || screen.current === null) return;
    const before = drawn.current;
    const now = open.map(({ id }) => id);
    drawn.current = now;
    if (before === undefined) return;
    const left = held.current;
    if (left !== undefined && !now.includes(left)) {
      held.current = undefined;
      if (document.activeElement === document.body) {
        refocus(screen.current, left, before, now);
        settling.current = performance.now();
      }
    }
    // Read after focus has moved, which may itself scroll the pane.
    const top = scrollPaneIn(screen.current)?.scrollTop ?? 0;
    const changed = before.length !== now.length || before.some((id, at) => now[at] !== id);
    const rowsMoved = changed && top !== scrolled.current ? now : movedRows(before, now);
    scrolled.current = top;
    if (rowsMoved.length === 0) return;
    const at = performance.now();
    const waiting = at - movedAt.current < SETTLE_MS;
    moved.current = new Set([...(waiting ? moved.current : []), ...rowsMoved]);
    movedAt.current = at;
  }, [open]);

  const early = useCallback((id: string) => {
    const at = performance.now();
    if (!moved.current.has(id) || at - movedAt.current >= SETTLE_MS) return false;
    movedAt.current = at;
    return true;
  }, []);

  return {
    early,
    screen: {
      ref: screen,
      onFocus: (event: FocusEvent) => {
        held.current = idOf(event.target);
        settling.current = undefined;
      },
      // The window losing focus leaves the element its own, to have back with the window's.
      onBlur: (event: FocusEvent) => {
        if (document.activeElement !== event.target) held.current = undefined;
      },
      onScrollCapture: (event: UIEvent) => {
        const pane = screen.current === null ? null : scrollPaneIn(screen.current);
        if (pane !== null && event.target === pane) scrolled.current = pane.scrollTop;
      },
      onKeyDownCapture: (event: KeyboardEvent) => {
        const since = settling.current;
        if (since === undefined) return;
        const tooSoon = acting.has(event.key) && event.timeStamp - since < SETTLE_MS;
        settling.current = tooSoon ? event.timeStamp : undefined;
        if (tooSoon) event.stopPropagation();
      },
    },
  };
}
