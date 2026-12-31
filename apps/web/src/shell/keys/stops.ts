import { lastPress } from "../terminal-focus.ts";

/**
 * What focus can stand on in a part of a page, in the order drawn: what its components mark with
 * `data-stop`, by a name that is told to what the part's keys do, and any link.
 */
export const stopsIn = (part: Element): HTMLElement[] =>
  [...part.querySelectorAll<HTMLElement>("[data-stop], a[href]")].filter(
    (stop) => !stop.matches(":disabled"),
  );

export const stopIn = (part: Element, name: string): HTMLElement | undefined =>
  stopsIn(part).find((stop) => stop.dataset["stop"] === name);

/** The first of `all` drawn after `on` (1), or the last before it (-1); one that holds it is neither. */
export function beyond(
  all: Iterable<HTMLElement>,
  on: Element,
  by: 1 | -1,
): HTMLElement | undefined {
  const side = by === 1 ? Node.DOCUMENT_POSITION_FOLLOWING : Node.DOCUMENT_POSITION_PRECEDING;
  const those = [...all].filter(
    (one) => !one.contains(on) && (on.compareDocumentPosition(one) & side) !== 0,
  );
  return those.at(by === 1 ? 0 : -1);
}

const partOf = (on: Element) => on.closest<HTMLElement>("[data-part]");
const paneOf = (on: Element) => on.closest(".bz-scroll-pane");

/** Whether `part` is too tall for its pane to show at once. */
export const isTall = (part: Element): boolean =>
  part.clientHeight > (paneOf(part)?.clientHeight ?? Infinity);

/** Whether `stop` is below its pane's edge, so that not all that stands above it can have been read. */
export function isBelow(stop: Element): boolean {
  const pane = paneOf(stop)?.getBoundingClientRect();
  return pane !== undefined && stop.getBoundingClientRect().top > pane.bottom;
}

/** What is read or written in, which can be too tall to show whole, rather than pressed. */
const READ = "[data-part], textarea";

/**
 * Whether `stop` is in sight in its pane: all of what is pressed, and some of what is read or written in,
 * as a part itself is.
 */
export function isInSight(stop: Element): boolean {
  const pane = paneOf(stop)?.getBoundingClientRect();
  if (pane === undefined) return true;
  const { top, bottom } = stop.getBoundingClientRect();
  if (stop.matches(READ)) return top <= pane.bottom && bottom >= pane.top;
  // A pixel of it may be lost to rounding.
  return top >= pane.top - 1 && bottom <= pane.bottom + 1;
}

/** Reads on in the pane `on` is in, down (1) or up (-1), by most of its height. */
export function readOn(on: Element, by: 1 | -1): void {
  const pane = paneOf(on);
  pane?.scrollBy({ top: by * 0.85 * pane.clientHeight });
}

/** The most around `stop` that its pane can show at once, up to its part: a question with its answers, say. */
function around(stop: Element): Element {
  const [part, pane] = [partOf(stop), paneOf(stop)];
  let most = stop;
  for (let next: Element | null = stop; next !== null && next !== pane; next = next.parentElement) {
    if (isTall(next)) break;
    // One with no box of its own can't be scrolled to.
    if (getComputedStyle(next).display !== "contents") most = next;
    if (next === part) break;
  }
  return most;
}

/**
 * Puts focus on `stop`, or on a part itself, with as much around it in sight as there is room for. It
 * is seen there if it `isSeen`, as for a person at the keys; else that is left to the browser.
 */
export function putOn(stop: HTMLElement, isSeen: boolean = lastPress() === "key"): void {
  stop.focus({ preventScroll: true, ...(isSeen && { focusVisible: true }) });
  const isLong = stop === partOf(stop) && isTall(stop);
  around(stop).scrollIntoView({ block: isLong ? "start" : "nearest" });
}
