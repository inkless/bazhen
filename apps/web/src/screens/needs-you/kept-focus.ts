import { type FocusEvent, type KeyboardEvent, useLayoutEffect, useRef } from "react";
import { scrollPaneIn } from "../../shell/ScrollPane.tsx";
import type { NeedRow } from "../../subjects/needs-you.ts";

/** How long a row given focus ignores the keys that act on it: as long as a double click may take. */
export const SETTLE_MS = 500;

const idOf = (element: Element) =>
  element.closest("[data-need]")?.getAttribute("data-need") ?? undefined;

/**
 * Keeps focus on the screen as the row holding it leaves `open`: it goes to the row that followed,
 * else to the one before, else to the scroll pane. Focus that has gone elsewhere is left there.
 * The handlers and the ref go on the screen's element.
 *
 * A key of `acting` pressed twice could so act on a row the person hasn't read, if the first press
 * closed the row before it. So the row given focus gets none of them until `SETTLE_MS` have passed
 * since it was, or since the last one it didn't get, or until another key is pressed.
 */
export function useKeptFocus(open: readonly NeedRow[], acting: ReadonlySet<string>) {
  const screen = useRef<HTMLElement>(null);
  const held = useRef<string>(undefined);
  const drawn = useRef<readonly string[]>([]);
  const settling = useRef<number>(undefined);

  useLayoutEffect(() => {
    const before = drawn.current;
    const now = open.map(({ id }) => id);
    drawn.current = now;
    const left = held.current;
    if (left === undefined || now.includes(left)) return;
    held.current = undefined;
    if (screen.current === null || document.activeElement !== document.body) return;
    const at = before.indexOf(left);
    const stays = (id: string) => now.includes(id);
    const next = before.slice(at + 1).find(stays) ?? before.slice(0, at).findLast(stays);
    const rows = [...screen.current.querySelectorAll<HTMLElement>("[data-need]")];
    (rows.find((row) => idOf(row) === next) ?? scrollPaneIn(screen.current))?.focus();
    settling.current = performance.now();
  }, [open]);

  return {
    ref: screen,
    onFocus: (event: FocusEvent) => {
      held.current = idOf(event.target);
      settling.current = undefined;
    },
    // The window losing focus leaves the element its own, to have back with the window's.
    onBlur: (event: FocusEvent) => {
      if (document.activeElement !== event.target) held.current = undefined;
    },
    onKeyDownCapture: (event: KeyboardEvent) => {
      const since = settling.current;
      if (since === undefined) return;
      const early = acting.has(event.key) && event.timeStamp - since < SETTLE_MS;
      settling.current = early ? event.timeStamp : undefined;
      if (early) event.stopPropagation();
    },
  };
}
