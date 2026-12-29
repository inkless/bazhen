import { type FocusEvent, useEffect, useLayoutEffect, useRef } from "react";

const SELECTED = '[data-current], [aria-current="page"]';

/** Scrolls `box`, and nothing around it, until the line `element` is in shows whole. */
function reveal(box: HTMLElement, element: Element) {
  const line = element.closest(".agent-line, .shell-line") ?? element;
  const around = box.getBoundingClientRect();
  const at = line.getBoundingClientRect();
  // A heading that stays in sight over its lines covers the top of the box.
  const head = line.closest(".fleet-group")?.firstElementChild?.clientHeight ?? 0;
  const top = at.top - head;
  const { bottom } = at;
  if (top < around.top) box.scrollTop -= around.top - top;
  else if (bottom > around.bottom)
    box.scrollTop += Math.min(bottom - around.bottom, top - around.top);
}

/** The agent whose line `element` is, and the list that is in. */
const placeOf = (element: Element | null) => ({
  agent: element?.closest("[data-agent]")?.getAttribute("data-agent") ?? null,
  list: element?.closest(".fleet-list") ?? null,
});

/**
 * For a box of lines that scrolls on its own: the line selected in it shows as it becomes selected
 * and as the box changes height, and one the keyboard moves to shows whole. An agent's line that
 * changes section is a new element, but was selected before, so the list stays where it is.
 */
export function useRevealedLines() {
  const ref = useRef<HTMLDivElement>(null);
  const shown = useRef<Element | null>(null);
  const place = useRef(placeOf(null));
  useLayoutEffect(() => {
    const box = ref.current;
    const selected = box?.querySelector(SELECTED) ?? null;
    if (selected === shown.current) return;
    shown.current = selected;
    const [was, is] = [place.current, placeOf(selected)];
    place.current = is;
    if (is.agent !== null && is.agent === was.agent && is.list === was.list) return;
    if (box !== null && selected !== null) reveal(box, selected);
  });
  useEffect(() => {
    const box = ref.current;
    if (box === null) return undefined;
    const resized = new ResizeObserver(() => {
      if (shown.current !== null) reveal(box, shown.current);
    });
    resized.observe(box);
    return () => resized.disconnect();
  }, []);
  const onFocus = (event: FocusEvent) => {
    const { target } = event;
    if (ref.current !== null && target.matches(":focus-visible")) reveal(ref.current, target);
  };
  return { ref, onFocus };
}
