import { type FocusEvent, type RefObject, useLayoutEffect, useRef } from "react";
import type { DrawnRow } from "./drawn-rows.ts";

const idOf = (element: Element) =>
  element.closest("[data-need]")?.getAttribute("data-need") ?? undefined;

/** Whether focus goes with the window alone: what had it keeps it, and has it back with the window's. */
export const isWindowLeft = ({ target }: FocusEvent): boolean => document.activeElement === target;

/**
 * Has `goOn` put focus somewhere as the row holding it leaves `rows`: it is given the row that
 * followed, else the one before, else nothing. Focus that has gone elsewhere is left there. The
 * handlers go on `place`, which holds the rows. `rows` is undefined until the list has loaded.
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

  return {
    onFocus: ({ target }: FocusEvent) => {
      held.current = idOf(target);
    },
    onBlur: (event: FocusEvent) => {
      if (!isWindowLeft(event)) held.current = undefined;
    },
  };
}
