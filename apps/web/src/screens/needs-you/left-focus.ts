import { type FocusEvent, type RefObject, useCallback, useLayoutEffect, useRef } from "react";
import type { DrawnRow } from "./drawn-rows.ts";

const idOf = (element: Element) =>
  element.closest("[data-need]")?.getAttribute("data-need") ?? undefined;

/**
 * Has `goOn` put focus somewhere as the row holding it leaves `rows`: it is given the row that
 * followed, else the one before, else nothing. Focus that has gone elsewhere is left there. The
 * `handlers` go on `place`, which holds the rows. `rows` is undefined until the list has loaded.
 * `heldRow` gives the row that holds focus, or held it as that fell to the page with what had it.
 */
export function useLeftFocus(
  rows: readonly DrawnRow[] | undefined,
  place: RefObject<HTMLElement | null>,
  goOn: (to: HTMLElement | undefined) => void,
) {
  const held = useRef<string>(undefined);
  const drawn = useRef<readonly string[]>([]);

  useLayoutEffect(() => {
    if (rows === undefined) return;
    const before = drawn.current;
    const now = rows.map(({ row }) => row.id);
    drawn.current = now;
    const left = held.current;
    if (left === undefined || now.includes(left)) return;
    held.current = undefined;
    if (document.activeElement !== document.body) return;
    const at = before.indexOf(left);
    const stays = (id: string) => now.includes(id);
    const next = before.slice(at + 1).find(stays) ?? before.slice(0, at).findLast(stays);
    const cards = place.current?.querySelectorAll<HTMLElement>("[data-need]") ?? [];
    goOn(next === undefined ? undefined : [...cards].find((card) => idOf(card) === next));
  }, [rows, place, goOn]);

  const heldRow = useCallback(() => held.current, []);
  const handlers = {
    onFocus: ({ target }: FocusEvent) => {
      held.current = idOf(target);
    },
    // The window losing focus leaves the element its own, to have back with the window's.
    onBlur: ({ target }: FocusEvent) => {
      if (document.activeElement !== target) held.current = undefined;
    },
  };
  return { handlers, heldRow };
}
