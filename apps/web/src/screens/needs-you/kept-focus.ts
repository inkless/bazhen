import { type FocusEvent, type KeyboardEvent, useCallback, useLayoutEffect, useRef } from "react";
import { scrollPaneIn } from "../../shell/ScrollPane.tsx";
import type { NeedRow } from "../../subjects/needs-you.ts";

/** How long a row ignores an answer nobody can have meant for it: as long as a double click may take. */
export const SETTLE_MS = 500;

const idOf = (element: Element) =>
  element.closest("[data-need]")?.getAttribute("data-need") ?? undefined;

/** Whether `pane` is scrolled to its very end, where losing a row moves those above it too. */
const atEnd = (pane: HTMLElement) =>
  pane.scrollTop > 0 && pane.scrollTop + pane.clientHeight >= pane.scrollHeight - 1;

/** The rows of `now` that may be where another was: all from the first place it differs. */
function movedRows(before: readonly string[], now: readonly string[], pane: HTMLElement | null) {
  const lost = before.some((id) => !now.includes(id));
  if (lost && pane !== null && atEnd(pane)) return now;
  const first = now.findIndex((id, at) => before[at] !== id);
  return first < 0 ? [] : now.slice(first);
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
 * A second click could likewise land on a row that has just moved under the pointer. `early` says
 * whether a click or tap on row `id` comes too soon after it moved, and if so restarts the wait.
 */
export function useKeptFocus(open: readonly NeedRow[] | undefined, acting: ReadonlySet<string>) {
  const screen = useRef<HTMLElement>(null);
  const held = useRef<string>(undefined);
  const drawn = useRef<readonly string[]>(undefined);
  const since = useRef(-Infinity);
  const keysWait = useRef(false);
  const moved = useRef<ReadonlySet<string>>(new Set());

  useLayoutEffect(() => {
    if (open === undefined) return;
    const before = drawn.current;
    const now = open.map(({ id }) => id);
    drawn.current = now;
    if (before === undefined || screen.current === null) return;
    const rowsMoved = movedRows(before, now, scrollPaneIn(screen.current));
    if (rowsMoved.length > 0) {
      const at = performance.now();
      const waiting = at - since.current < SETTLE_MS;
      moved.current = new Set([...(waiting ? moved.current : []), ...rowsMoved]);
      keysWait.current &&= waiting;
      since.current = at;
    }
    const left = held.current;
    if (left === undefined || now.includes(left)) return;
    held.current = undefined;
    if (document.activeElement !== document.body) return;
    const at = before.indexOf(left);
    const stays = (id: string) => now.includes(id);
    const next = before.slice(at + 1).find(stays) ?? before.slice(0, at).findLast(stays);
    const rows = [...screen.current.querySelectorAll<HTMLElement>("[data-need]")];
    (rows.find((row) => idOf(row) === next) ?? scrollPaneIn(screen.current))?.focus();
    keysWait.current = true;
    since.current = performance.now();
  }, [open]);

  const early = useCallback((id: string) => {
    const at = performance.now();
    if (!moved.current.has(id) || at - since.current >= SETTLE_MS) return false;
    since.current = at;
    return true;
  }, []);

  return {
    early,
    screen: {
      ref: screen,
      onFocus: (event: FocusEvent) => {
        held.current = idOf(event.target);
        keysWait.current = false;
      },
      // The window losing focus leaves the element its own, to have back with the window's.
      onBlur: (event: FocusEvent) => {
        if (document.activeElement !== event.target) held.current = undefined;
      },
      onKeyDownCapture: (event: KeyboardEvent) => {
        if (!keysWait.current) return;
        const tooSoon = acting.has(event.key) && event.timeStamp - since.current < SETTLE_MS;
        keysWait.current = tooSoon;
        if (!tooSoon) return;
        since.current = event.timeStamp;
        event.stopPropagation();
      },
    },
  };
}
