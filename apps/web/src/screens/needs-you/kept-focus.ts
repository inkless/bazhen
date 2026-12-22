import { type FocusEvent, useLayoutEffect, useRef } from "react";
import { scrollPaneIn } from "../../shell/ScrollPane.tsx";
import type { NeedRow } from "../../subjects/needs-you.ts";

const idOf = (element: Element) =>
  element.closest("[data-need]")?.getAttribute("data-need") ?? undefined;

/**
 * Keeps focus on the screen as the row holding it leaves `open`: it goes to the row that followed,
 * else to the one before, else to the scroll pane. Focus that has gone elsewhere is left there.
 * The handlers and the ref go on the screen's element.
 */
export function useKeptFocus(open: readonly NeedRow[]) {
  const screen = useRef<HTMLElement>(null);
  const held = useRef<string>(undefined);
  const drawn = useRef<readonly string[]>([]);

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
  }, [open]);

  return {
    ref: screen,
    onFocus: (event: FocusEvent) => {
      held.current = idOf(event.target);
    },
    // The window losing focus leaves the element its own, to have back with the window's.
    onBlur: (event: FocusEvent) => {
      if (document.activeElement !== event.target) held.current = undefined;
    },
  };
}
