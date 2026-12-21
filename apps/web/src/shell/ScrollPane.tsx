import "./scroll-pane.css";
import type { ReactNode } from "react";

/**
 * The pane a screen scrolls its content in, under a head that stays put, filling what the head
 * leaves of a column. It takes focus, as Page Down and Space scroll only what holds focus or
 * contains it, and the shell puts focus here when it would otherwise put it on the centre. One per
 * screen: the shell takes the first it finds.
 */
export function ScrollPane({ label, children }: { label: string; children?: ReactNode }) {
  return (
    <div className="bz-scroll-pane" role="region" aria-label={label} tabIndex={0}>
      {children}
    </div>
  );
}

/** The first scroll pane in `region`, if a screen drew one there. */
export const scrollPaneIn = (region: Element) =>
  region.querySelector<HTMLElement>(".bz-scroll-pane");
