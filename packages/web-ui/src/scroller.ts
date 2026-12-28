/** What `element` is scrolled in. */
export function scrollerOf(element: Element): Element | null {
  let at = element.parentElement;
  while (at !== null && !/auto|scroll/.test(getComputedStyle(at).overflowY)) at = at.parentElement;
  return at;
}

/** Scrolls `pane` to what is `top` px down from its first line and `height` high, in its middle, if it isn't in sight. */
export function bringIntoSight(pane: Element, top: number, height: number) {
  const isAbove = top < pane.scrollTop;
  if (!isAbove && top + height <= pane.scrollTop + pane.clientHeight) return;
  pane.scrollTo(0, top - (pane.clientHeight - height) / 2);
}

/** How far `element` is down from the first line of `pane`, which it is scrolled in, in px. */
export const topIn = (pane: Element, element: Element) =>
  pane.scrollTop + element.getBoundingClientRect().top - pane.getBoundingClientRect().top;
