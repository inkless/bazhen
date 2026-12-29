import { use, useEffect, useLayoutEffect, useRef, type ReactNode, type RefObject } from "react";
import {
  Heading,
  OverlayTriggerStateContext,
  Sheet as AriaSheet,
  SheetBackdrop,
  SheetContent,
  SheetOverlay,
  SheetTrigger,
} from "react-aria-components";
import { Button } from "./Button.tsx";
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
          <TakeKeys sheet={sheet} isExiting={isExiting} />
          <LeaveFocus sheet={sheet} isExiting={isExiting} />
          <ShowField sheet={sheet} />
          <SheetBackdrop className="sheet-backdrop" />
          <AriaSheet ref={sheet} className="sheet">
            <SheetContent className="sheet-content">
              <div className="sheet-header">
                <Heading slot="title" className="dialog-title">
                  {title}
                </Heading>
                <Button slot="close">Close</Button>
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
 * may end its mark of entering before the slide, so entering lasts until it first reaches its edge.
 *
 * Nothing is taken on before React Aria starts the slide. It first jumps the sheet off its edge, and
 * waits there while a touch keyboard may come, then jumps again. A sheet brought in between was
 * jumped off as if swiped away, which closed it, or in Chromium never slid at all.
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
  const started = useRef(false);
  useEffect(() => {
    // React Aria asked for its slide on the next frame before this did, so that is first.
    if (isEntering) requestAnimationFrame(() => (started.current = true));
  }, [isEntering]);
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
      if (!isExiting && (!started.current || (!isEntering && reached))) return;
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

const MODIFIERS: ReadonlySet<string> = new Set(["Alt", "Control", "Meta", "Shift"]);

/**
 * React Aria leaves focus on the page behind a sheet until it has slid in, as moving it stops the
 * slide on iOS. A key pressed before that would be the page's: Escape left the sheet open, Tab was
 * lost, and text went to a terminal. So a sheet without focus yet closes on Escape, and takes focus
 * for any other key, which the browser then does from there. It listens after the window's capture,
 * where the app takes its own keys.
 */
function TakeKeys({
  sheet,
  isExiting,
}: {
  sheet: RefObject<HTMLDivElement | null>;
  isExiting: boolean;
}) {
  const state = use(OverlayTriggerStateContext);
  const latest = useRef(state);
  useLayoutEffect(() => {
    latest.current = state;
  });
  const hadFocus = useRef(false);
  // One listener for the whole slide: a key can have the page draw this anew before it gets here,
  // and the browser doesn't tell a listener added since.
  useEffect(() => {
    const element = sheet.current;
    if (element === null || isExiting) return undefined;
    const settle = () => {
      hadFocus.current = true;
    };
    const take = (event: KeyboardEvent) => {
      if (hadFocus.current || MODIFIERS.has(event.key) || !(event.target instanceof Node)) return;
      // What is drawn after the sheet opened over it.
      if (element.compareDocumentPosition(event.target) & Node.DOCUMENT_POSITION_FOLLOWING) return;
      event.stopPropagation();
      if (event.key === "Escape") {
        event.preventDefault();
        latest.current?.close();
      } else {
        element.querySelector<HTMLElement>("[role=dialog]")?.focus({ preventScroll: true });
      }
    };
    element.addEventListener("focusin", settle);
    document.addEventListener("keydown", take, { capture: true });
    return () => {
      element.removeEventListener("focusin", settle);
      document.removeEventListener("keydown", take, { capture: true });
    };
  }, [sheet, isExiting]);
  return null;
}

/**
 * A sheet takes focus once it has slid in, which the browser may say only as it is closing. By then
 * the choice that closed it may have put focus where it belongs on the page, so a closing sheet
 * gives back what it takes from there. Focus still on what had it as the sheet opened was put
 * nowhere, and goes where it goes after any other close.
 */
function LeaveFocus({
  sheet,
  isExiting,
}: {
  sheet: RefObject<HTMLDivElement | null>;
  isExiting: boolean;
}) {
  const opener = useRef<Element | null>(null);
  useLayoutEffect(() => {
    opener.current = document.activeElement;
  }, []);
  // Before the sheet's own effects, one of which takes the focus.
  useLayoutEffect(() => {
    const element = sheet.current;
    if (element === null || !isExiting) return undefined;
    const giveBack = ({ relatedTarget: had }: FocusEvent) => {
      if (!(had instanceof HTMLElement) || had === opener.current || element.contains(had)) return;
      had.focus({ preventScroll: true });
    };
    element.addEventListener("focusin", giveBack);
    return () => element.removeEventListener("focusin", giveBack);
  }, [sheet, isExiting]);
  return null;
}

/**
 * A soft keyboard takes room from the sheet after the browser brought the field typed in into sight,
 * and may leave it past what the sheet now shows. So each time the room changes it is brought back,
 * by what scrolls inside the sheet alone: `scrollIntoView` would also scroll the sheet, which slides
 * by scrolling, and one stopped as it slides in closes.
 */
function ShowField({ sheet }: { sheet: RefObject<HTMLDivElement | null> }) {
  useEffect(() => {
    const content = sheet.current?.querySelector("[data-sheet-content]");
    if (content === null || content === undefined) return undefined;
    const observer = new ResizeObserver(() => {
      const field = document.activeElement;
      if (field?.matches("input, textarea") !== true || !content.contains(field)) return;
      const scroller = scrollerOf(field, content);
      if (scroller !== null) scroller.scrollTop += pastEdge(field, scroller);
    });
    observer.observe(content);
    return () => observer.disconnect();
  }, [sheet]);
  return null;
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
