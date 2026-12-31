import "./scroll-pane.css";
import { type ReactNode, useLayoutEffect, useRef } from "react";

/** What puts focus where the screen of a pane has it begin, for each that says so. */
const begins = new WeakMap<Element, () => void>();

/**
 * The pane a screen scrolls its content in, under a head that stays put, filling what the head
 * leaves of a column. It takes focus, as Page Down and Space scroll only what holds focus or
 * contains it, and the shell puts focus here when it would otherwise put it on the centre: on the
 * first it finds, so a screen of two draws the one to read first. A screen whose focus begins at
 * something in the pane puts it there by `begin`, which the shell calls instead.
 */
export function ScrollPane({
  label,
  begin,
  children,
}: {
  label: string;
  begin?: () => void;
  children?: ReactNode;
}) {
  const own = useRef<HTMLDivElement>(null);
  useLayoutEffect(() => {
    const pane = own.current;
    if (pane === null || begin === undefined) return undefined;
    begins.set(pane, begin);
    return () => void begins.delete(pane);
  }, [begin]);
  return (
    <div ref={own} className="bz-scroll-pane" role="region" aria-label={label} tabIndex={0}>
      {children}
    </div>
  );
}

/** The first scroll pane in `region`, if a screen drew one there. */
export const scrollPaneIn = (region: Element) =>
  region.querySelector<HTMLElement>(".bz-scroll-pane");

/** Puts focus where the screen of `pane` has it begin: on the pane itself, unless that says otherwise. */
export function beginIn(pane: HTMLElement): void {
  const begin = begins.get(pane);
  if (begin === undefined) pane.focus();
  else begin();
}

/** The class of what the shell scrolls Details in, on every size of window. */
export const DETAILS_PANE = "bz-shell-details-body";

/** What scrolls the Details that `inside` is in, if it is in any. */
export const detailsPaneAround = (inside: Element) =>
  inside.closest<HTMLElement>(`.${DETAILS_PANE}`);
