/**
 * Keeps the field typed in inside `content` in sight as that changes size, until what it answers is
 * called. A soft keyboard takes room from a sheet after the browser brought the field into sight, and
 * may leave it past what the sheet now shows. It is brought back by what scrolls inside `content`
 * alone: `scrollIntoView` would also scroll what a sheet slides by, and one stopped as it slides in
 * closes.
 */
export function keepFieldShown(content: Element): () => void {
  const observer = new ResizeObserver(() => {
    const field = document.activeElement;
    if (field?.matches("input, textarea") !== true || !content.contains(field)) return;
    const scroller = scrollerOf(field, content);
    if (scroller !== null) scroller.scrollTop += pastEdge(field, scroller);
  });
  // What stays beside the scroller takes from its room too, as a line that comes does.
  for (const part of [content, ...content.children]) observer.observe(part);
  return () => observer.disconnect();
}

/** What scrolls `typed` up and down inside `content`, or null where nothing does. */
function scrollerOf(typed: Element, content: Element): Element | null {
  for (let at = typed.parentElement; at !== null && at !== content; at = at.parentElement) {
    const { overflowY } = getComputedStyle(at);
    if (overflowY === "auto" || overflowY === "scroll") return at;
  }
  return null;
}

/** How far `typed` is past the nearer edge of what `scroller` shows, less than 0 over its top. */
function pastEdge(typed: Element, scroller: Element): number {
  const { scrollPaddingTop, scrollPaddingBottom } = getComputedStyle(scroller);
  const [shown, at] = [scroller.getBoundingClientRect(), typed.getBoundingClientRect()];
  // `auto` is no number.
  const over = at.top - shown.top - (Number.parseFloat(scrollPaddingTop) || 0);
  const under = at.bottom - shown.bottom + (Number.parseFloat(scrollPaddingBottom) || 0);
  return over < 0 ? over : Math.max(0, Math.min(under, over));
}
