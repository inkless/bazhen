import type { PartKeys } from "../../shell/keys/part.ts";
import { beyond, isBelow, isTall, putOn, readOn, stopIn, stopsIn } from "../../shell/keys/stops.ts";
import { isBox } from "./card-stops.ts";

const cardOf = (on: Element) => on.closest<HTMLElement>("[data-need]");

/**
 * Puts focus where `card` begins, which it says itself (`data-begin`). One too tall to be seen at once
 * is read first, unless something of it is only left to send. `isSeen` is as `putOn` has it.
 */
export function beginOn(card: HTMLElement, isSeen?: boolean): void {
  const { begin = "" } = card.dataset;
  const stop = begin === "send" || !isTall(card) ? stopIn(card, begin) : undefined;
  putOn(stop ?? card, isSeen);
}

/**
 * What the keys do anywhere on the screen, with focus on `on`: they go through all its cards offer,
 * and what comes before and after them.
 */
export function screenKeys(
  screen: HTMLElement,
  on: HTMLElement,
): PartKeys<"cursor.move" | "cursor.step" | "cursor.next" | "cursor.previous"> {
  const cards = screen.querySelectorAll<HTMLElement>("[data-need]");
  const beside = (by: 1 | -1) => beyond(cards, on, by);
  /** A letter stops at no box, where the next would be typed. */
  const step = (by: 1 | -1, isPastBoxes: boolean, isHeld: boolean) => {
    const stops = stopsIn(screen).filter((stop) => !(isPastBoxes && isBox(stop)));
    const to = beyond(stops, on, by);
    const card = beside(by);
    if (card === undefined || (to !== undefined && cardOf(to) === cardOf(on))) {
      if (to === undefined) return;
      // One held to get to the first card stops there.
      if (by === -1 && isHeld && cardOf(to) !== cardOf(on)) return;
      // From the card itself, or a link in it, what stands between is read before it is gone past.
      if (by === 1 && cardOf(on) !== null && !on.matches("[data-stop]") && isBelow(to))
        readOn(on, 1);
      else putOn(to);
      return;
    }
    if (by === 1) beginOn(card);
    else putOn(stops.findLast((stop) => card.contains(stop)) ?? card);
  };
  /**
   * Goes to the card beside, and round at either end: to where this one begins, where it is alone.
   * In a box with more of its card that way, as Send, Tab is the browser's.
   */
  const go = (by: 1 | -1) => {
    const own = cardOf(on);
    const [top] = cards;
    // From the pane, where the cursor is on no card yet.
    if (own === null && by === 1 && top !== undefined && on.contains(top))
      return () => beginOn(top);
    if (own === null || (isBox(on) && beyond(stopsIn(own), on, by) !== undefined)) return undefined;
    const card = beside(by) ?? [...cards].at(by === 1 ? 0 : -1) ?? own;
    // One with words to send begins on Send, which would hold Tab there.
    const isStuck = card === own && on.dataset["stop"] === "send";
    const first = isStuck ? stopsIn(own).find((stop) => stop.matches("[data-stop]")) : undefined;
    return () => (first === undefined ? beginOn(card) : putOn(first));
  };
  return {
    "cursor.move": (at, isHeld) => step(at === 0 ? 1 : -1, false, isHeld),
    "cursor.step": (at, isHeld) => step(at % 2 === 0 ? 1 : -1, true, isHeld),
    "cursor.next": go(1),
    "cursor.previous": go(-1),
  };
}
