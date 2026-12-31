import { type FocusEvent, type RefObject, useLayoutEffect, useRef } from "react";
import { type NeedRow, useDraft } from "../../subjects/needs-you.ts";
import { isBox } from "./card-stops.ts";

/**
 * What focus coming to `card` and leaving it means for the words in its box, and where focus goes as
 * the row `isEnded` or its box `isOver` under it. The handlers go on the card's element.
 */
export function useBoxFocus(
  card: RefObject<HTMLElement | null>,
  row: NeedRow,
  { isOver, isEnded }: { isOver: boolean; isEnded: boolean },
) {
  const { drafts } = useDraft(row.id);
  const holdsFocus = useRef(false);
  const pressing = useRef<AbortController>(null);
  // What had focus may go as the row says it is over: a button it no longer offers.
  useLayoutEffect(() => {
    if ((isOver || isEnded) && holdsFocus.current && document.activeElement === document.body) {
      card.current?.focus();
    }
  }, [card, isOver, isEnded]);
  const onFocus = ({ target }: FocusEvent) => {
    holdsFocus.current = true;
    if (isBox(target)) drafts.enter(row);
  };
  // The window losing focus leaves the element its own, to have back with the window's.
  const onBlur = ({ target, relatedTarget: next }: FocusEvent) => {
    if (document.activeElement === target) return;
    holdsFocus.current = false;
    // A closed card with an empty box goes as focus leaves it, but not under a press of a button
    // of its own, which would then do nothing.
    const toButton = next !== card.current && card.current?.contains(next) === true;
    if (!isOver || !(toButton || pressing.current !== null)) drafts.leave(row.id);
  };
  // Not every browser gives a pressed button focus, and a touch takes it from the box only after
  // the finger lifts, so a press lasts until its click. One that ends in none lasts to the next.
  const onPointerDown = () => {
    const held = new AbortController();
    pressing.current = held;
    const end = () => {
      held.abort();
      // After the click has pressed its button.
      setTimeout(() => {
        if (pressing.current !== held) return;
        pressing.current = null;
        if (card.current?.contains(document.activeElement) !== true) drafts.leave(row.id);
      });
    };
    const heard = { capture: true, signal: held.signal };
    for (const last of ["click", "pointercancel", "pointerdown"]) {
      document.addEventListener(last, end, heard);
    }
  };
  return { onFocus, onBlur, onPointerDownCapture: onPointerDown };
}
