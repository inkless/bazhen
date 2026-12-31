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

/** Whether nothing of `on` is in sight in its pane, as after it was scrolled away. */
export function isAway(on: Element): boolean {
  const pane = paneOf(on)?.getBoundingClientRect();
  return pane !== undefined && (isBelow(on) || on.getBoundingClientRect().bottom < pane.top);
}

/** Reads on in the pane `on` is in, down (1) or up (-1), by most of its height. */
export function readOn(on: Element, by: 1 | -1): void {
  const pane = paneOf(on);
  pane?.scrollBy({ top: by * 0.85 * pane.clientHeight });
}

/** Puts focus on `stop`, or on a part itself, with all of the part in sight where there is room. */
export function putOn(stop: HTMLElement): void {
  const part = partOf(stop) ?? stop;
  stop.focus({ preventScroll: true });
  if (isTall(part)) stop.scrollIntoView({ block: stop === part ? "start" : "nearest" });
  else part.scrollIntoView({ block: "nearest" });
}
