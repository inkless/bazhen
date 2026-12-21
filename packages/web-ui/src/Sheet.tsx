import { useEffect, useRef, type ReactNode, type RefObject } from "react";
import {
  Heading,
  Sheet as AriaSheet,
  SheetBackdrop,
  SheetContent,
  SheetOverlay,
  SheetTrigger,
} from "react-aria-components";
import { IconButton } from "./Button.tsx";
import type { Opening } from "./Dialog.tsx";
import { useScrollFocus } from "./scroll-focus.ts";
import { toEdge } from "./sheet-edge.ts";

export type SheetProps = Opening & {
  title: string;
  children: ReactNode;
  /**
   * The edge it slides from: `end` for a panel beside the work (Details, Needs you), `start` for
   * a drawer (the fleet), `bottom` on a phone. `start` and `end` mirror right to left.
   */
  side: "start" | "end" | "bottom";
};

/**
 * A panel that slides over the page from an edge, modal, with a heading and a close button. A
 * finger can swipe it back off. Its body is its one scroller.
 */
export function Sheet({ trigger, isOpen, onOpenChange, title, children, side }: SheetProps) {
  const body = useScrollFocus();
  const sheet = useRef<HTMLDivElement>(null);
  const overlay = (
    <SheetOverlay
      position={side}
      className="sheet-overlay"
      {...(trigger === undefined ? { isOpen, onOpenChange } : {})}
    >
      {({ isEntering, isExiting }) => (
        <>
          <KeepSliding sheet={sheet} isEntering={isEntering} isExiting={isExiting} />
          <SheetBackdrop className="sheet-backdrop" />
          <AriaSheet ref={sheet} className="sheet">
            <SheetContent className="sheet-content">
              <div className="sheet-header">
                <Heading slot="title" className="dialog-title">
                  {title}
                </Heading>
                <IconButton slot="close" icon="x" aria-label="Close" />
              </div>
              <div className="sheet-body" {...body}>
                {children}
              </div>
            </SheetContent>
          </AriaSheet>
        </>
      )}
    </SheetOverlay>
  );
  if (trigger === undefined) return overlay;
  return (
    <SheetTrigger {...(onOpenChange === undefined ? {} : { onOpenChange })}>
      {trigger}
      {overlay}
    </SheetTrigger>
  );
}

/**
 * A sheet slides by smooth-scrolling a scroller twice the window's size, and focus moved into it
 * as it slides, or any other scroll, cuts that slide short: it stopped open off the window, with
 * focus in a modal no one could see, or closed and still on it. So while it moves, a slide cut
 * short is taken on to where it was going: its edge as it opens, off it as it closes. React Aria
 * doesn't mark every sheet that enters, so entering lasts until it first reaches its edge.
 */
function KeepSliding({
  sheet,
  isEntering,
  isExiting,
}: {
  sheet: RefObject<HTMLDivElement | null>;
  isEntering: boolean;
  isExiting: boolean;
}) {
  useEffect(() => {
    const element = sheet.current;
    const scroller = element?.closest<HTMLElement>("[data-sheet-scroll]");
    if (element === null || element === undefined || scroller === null || scroller === undefined) {
      return undefined;
    }
    let reached = false;
    let frame = 0;
    const watch = () => {
      const left = toEdge(element, "in");
      reached = Math.abs(left.left) <= 1 && Math.abs(left.top) <= 1;
      if (!reached) frame = requestAnimationFrame(watch);
    };
    if (!isExiting) watch();
    const resume = () => {
      if (!isExiting && !isEntering && reached) return;
      const left = toEdge(element, isExiting ? "out" : "in");
      if (Math.abs(left.left) <= 1 && Math.abs(left.top) <= 1) return;
      const still = matchMedia("(prefers-reduced-motion: reduce)").matches;
      scroller.scrollBy({ ...left, behavior: still ? "auto" : "smooth" });
    };
    // Focus scrolls as it lands, so the slide is taken on after it.
    const resumeAfterFocus = () => requestAnimationFrame(resume);
    scroller.addEventListener("scrollend", resume);
    scroller.addEventListener("focusin", resumeAfterFocus);
    return () => {
      cancelAnimationFrame(frame);
      scroller.removeEventListener("scrollend", resume);
      scroller.removeEventListener("focusin", resumeAfterFocus);
    };
  }, [sheet, isEntering, isExiting]);
  return null;
}
