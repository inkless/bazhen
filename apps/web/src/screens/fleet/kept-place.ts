import { type RefObject, useCallback, useLayoutEffect, useRef } from "react";

/** The nearest box around `element` that is scrolled down. */
function scrolledAround(element: Element | null): Element | null {
  let box = element?.parentElement ?? null;
  while (box !== null && box.scrollTop === 0) box = box.parentElement;
  return box;
}

/** How far down the page each agent's line in `list` is that shows in `box`. */
function placesIn(list: Element, box: Element): ReadonlyMap<string | null, number> {
  const around = box.getBoundingClientRect();
  const lines = [...list.querySelectorAll("[data-agent]")].map(
    (line) => [line.getAttribute("data-agent"), line.getBoundingClientRect()] as const,
  );
  return new Map(
    lines.flatMap(([id, { top, bottom }]) =>
      bottom > around.top && top < around.bottom ? [[id, top]] : [],
    ),
  );
}

/**
 * Gives a function to call as `list`'s lines are about to be drawn in another order: those in sight
 * then stay where they are on the screen, but for the few that move themselves. A list scrolled to
 * its top stays there.
 */
export function useKeptPlace(list: RefObject<HTMLElement | null>): () => void {
  const kept = useRef<{ box: Element; places: ReadonlyMap<string | null, number> } | null>(null);
  useLayoutEffect(() => {
    if (kept.current === null) return;
    const { box, places } = kept.current;
    kept.current = null;
    const moves = [...(list.current?.querySelectorAll("[data-agent]") ?? [])]
      .flatMap((line) => {
        const was = places.get(line.getAttribute("data-agent"));
        return was === undefined ? [] : [line.getBoundingClientRect().top - was];
      })
      .toSorted((a, b) => a - b);
    // One line that moves far leaves the middle move as it was: that of the lines around it.
    box.scrollTop += moves[Math.floor(moves.length / 2)] ?? 0;
  });
  return useCallback(() => {
    const box = scrolledAround(list.current);
    if (list.current !== null && box !== null) {
      kept.current = { box, places: placesIn(list.current, box) };
    }
  }, [list]);
}
