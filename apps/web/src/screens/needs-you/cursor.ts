import type { PartKeys } from "../../shell/keys/part.ts";
import { beyond, isAway, isTall, putOn, stopIn, stopsIn } from "../../shell/keys/stops.ts";
import { isBox } from "./card-stops.ts";

const cardOf = (on: Element) => on.closest<HTMLElement>("[data-need]");

/**
 * Puts focus where `card` begins, which it says itself (`data-begin`). One too tall to be seen at once
 * is read first, unless something of it is only left to send.
 */
export function beginOn(card: HTMLElement): void {
  const { begin = "" } = card.dataset;
  const stop = begin === "send" || !isTall(card) ? stopIn(card, begin) : undefined;
  putOn(stop ?? card);
}

/**
 * Brings back the card focus is on, `on`, where it was scrolled away, and says whether it had to: no key
 * answers a card the person doesn't see.
 */
export function bringBack(on: HTMLElement): boolean {
  if (cardOf(on) === null || !isAway(on)) return false;
  putOn(on);
  return true;
}

/**
 * What the keys do anywhere on the screen, with focus on `on`: they go through all its cards offer,
 * and what comes after them. `moved` is told as focus goes to another card.
 */
export function screenKeys(
  screen: HTMLElement,
  on: HTMLElement,
  moved: () => void,
): PartKeys<"cursor.move" | "cursor.step" | "cursor.next" | "cursor.previous"> {
  const beside = (by: 1 | -1) => beyond(screen.querySelectorAll("[data-need]"), on, by);
  /** A letter stops at no box, where the next would be typed. */
  const step = (by: 1 | -1, isPastBoxes: boolean) => {
    const stops = stopsIn(screen).filter((stop) => !(isPastBoxes && isBox(stop)));
    const to = beyond(stops, on, by);
    const card = beside(by);
    if (card === undefined || (to !== undefined && cardOf(to) === cardOf(on))) {
      if (to !== undefined) putOn(to);
      return;
    }
    moved();
    if (by === 1) beginOn(card);
    else putOn(stops.findLast((stop) => card.contains(stop)) ?? card);
  };
  /** Goes to the card beside; at either end Tab is the browser's, so that it leaves the page. */
  const go = (by: 1 | -1) => {
    const card = cardOf(on) === null ? undefined : beside(by);
    if (card === undefined) return undefined;
    return () => {
      moved();
      beginOn(card);
    };
  };
  return {
    "cursor.move": (at) => step(at === 0 ? 1 : -1, false),
    "cursor.step": (at) => step(at % 2 === 0 ? 1 : -1, true),
    "cursor.next": go(1),
    "cursor.previous": go(-1),
  };
}
