import { isApple } from "@bazhen/web-ui/keys.ts";
import { type RefObject, useEffect, useSyncExternalStore } from "react";
import { COVERED, findFocus, onceFree } from "./find-focus.ts";
import { useAppKey } from "./keys/AppKeys.tsx";
import { answerAsked } from "./keys/frame-keys.ts";
import { PAGE, behindModal } from "./keys/listen.ts";
import { CTRL_F_PRESSES, listenForCtrlF } from "./keys/page-keys.ts";
import { scrollPaneIn } from "./ScrollPane.tsx";

/**
 * What the page does for the desktop app's bar that finds words in it. The app draws the bar over the
 * page and searches with Chromium's own search, the one that reads a closed frame too. The page says
 * what is to be searched, and where the bar goes. `apps/electron/src/find-in-page.ts` is the other
 * half. In a browser nothing of this comes about: the browser has a search of its own.
 */

/** What the app speaks to the page by. The two are updated apart, so its meaning stays. */
export const FIND_EVENT = "bazhen-find";

/** Where the bar goes, in the page's own px. */
export interface Place {
  readonly x: number;
  readonly y: number;
  readonly width: number;
}

/** What the page tells the app. */
export type Told =
  | (Place & { readonly is: "open" | "moved" })
  /** There is nothing to search any more. */
  | { readonly is: "gone" };

/** What the app asks of the page. */
export type Asked =
  /** To be told, once, by `tell`. */
  | { readonly is: "wait"; readonly tell: (what: Told) => void }
  /** To keep all but the document out of the search that comes now, and to let it back. */
  | { readonly is: "look" }
  | { readonly is: "looked" }
  /** The person went from the page to the open bar, by a press on it. */
  | { readonly is: "left" }
  /** The bar has gone; `hadKeyboard` where the keyboard was in it. */
  | { readonly is: "done"; readonly hadKeyboard: boolean };

/** How wide the bar is, with the room around it for its shadow. */
const BAR_WIDTH = 364;
/** What it leaves free of a document's scrollbar. */
const BESIDE_IT = 6;
/** In less than this the bar would lie over the first words, so the document makes a line for it. */
const NARROW = 600;
/** A search the app gave up, or one of an app that has gone, is over by then for the page too. */
export const LOOK_MS = 2_500;

const isAsked = (what: unknown): what is Asked =>
  typeof what === "object" && what !== null && "is" in what;

/** Takes all beside `document` out of reach, up to the page's body, and answers what lets it back. */
function setApart(document: Element): () => void {
  const apart: HTMLElement[] = [];
  for (let at = document; at.parentElement !== null && at !== at.ownerDocument.body;) {
    for (const beside of at.parentElement.children) {
      // One that is inert already is somebody else's to let back.
      if (beside === at || !(beside instanceof HTMLElement) || beside.inert) continue;
      beside.inert = true;
      apart.push(beside);
    }
    at = at.parentElement;
  }
  return () => {
    for (const beside of apart) beside.inert = false;
  };
}

/** Where the bar goes over `pane`, which makes a line for it where it is narrow (`scroll-pane.css`). */
const placeOver = (pane: HTMLElement): Place => {
  const isNarrow = pane.getBoundingClientRect().width < NARROW;
  pane.toggleAttribute("data-finds", isNarrow);
  const { x, y, right, width } = pane.getBoundingClientRect();
  if (!isNarrow) return { x: right - BAR_WIDTH - BESIDE_IT, y, width: BAR_WIDTH };
  return { x, y: y - Number.parseFloat(getComputedStyle(pane).marginTop), width };
};

const nothing = () => {};

/** The page's side of the search. One is enough for a page, as it shows one document at a time. */
export function pageFinder(window: Window) {
  const { document } = window;
  /** What can be searched now. */
  let offered: HTMLElement | null = null;
  /** What had the focus as the person asked for the bar before there was a document to search. */
  let askedIn: Element | null = null;
  /** How many wait for a document to come, or have one. */
  let expected = 0;
  /** What is searched, while the bar is open. */
  let searched: { readonly pane: HTMLElement; readonly close: () => void } | null = null;
  /** What was searched last, which gets the focus where nothing else had it. */
  let last: HTMLElement | null = null;
  const focus = findFocus(window);
  let tell: ((what: Told) => void) | null = null;
  let untold: Told | null = null;
  let letBack = nothing;
  let canFind = false;
  const listeners = new Set<() => void>();

  const say = (what: Told) => {
    // An app that hasn't heard of the opening yet hears of it at the newest place.
    untold = what.is === "moved" && untold?.is === "open" ? { ...what, is: "open" } : what;
    if (tell === null) return;
    const [to, now] = [tell, untold];
    tell = untold = null;
    to(now);
  };

  const looked = () => {
    letBack();
    letBack = nothing;
  };
  const look = () => {
    looked();
    if (searched === null) return;
    const refocus = focus.hold(searched.pane);
    const back = setApart(searched.pane);
    // Whatever becomes of the app's search, the page can be pressed again.
    const late = window.setTimeout(looked, LOOK_MS);
    letBack = () => {
      window.clearTimeout(late);
      back();
      refocus();
    };
  };

  const open = () => {
    if (offered === null) {
      askedIn = document.activeElement ?? document.body;
      return;
    }
    const root = document.getElementById("root");
    if (behindModal(root)) {
      onceFree(root, open);
      return;
    }
    const pane = offered;
    // Asked for from the bar itself, the person isn't in the page.
    if (document.hasFocus()) focus.leave();
    if (searched === null) {
      last = pane;
      const moves = new ResizeObserver(() => {
        if (searched !== null) say({ is: "moved", ...placeOver(pane) });
      });
      moves.observe(pane);
      const covers = new MutationObserver(() => {
        if (behindModal(root)) close();
      });
      if (root !== null) covers.observe(root, COVERED);
      searched = {
        pane,
        close() {
          moves.disconnect();
          covers.disconnect();
          pane.removeAttribute("data-finds");
        },
      };
    }
    say({ is: "open", ...placeOver(pane) });
  };
  const end = () => {
    looked();
    searched?.close();
    searched = null;
  };
  /** Ends the search from here. What had the focus gets it back once the app says that it is done. */
  const close = () => {
    if (searched === null) return;
    end();
    say({ is: "gone" });
  };
  const done = (hadKeyboard: boolean) => {
    end();
    if (hadKeyboard && last !== null) focus.giveBack(last);
    else focus.stay();
  };

  const hear = (event: Event) => {
    if (!(event instanceof CustomEvent)) return;
    const asked: unknown = event.detail;
    if (!isAsked(asked)) return;
    if (asked.is === "wait") {
      ({ tell } = asked);
      if (untold !== null) say(untold);
      if (canFind) return;
      canFind = true;
      for (const listener of listeners) listener();
    }
    if (asked.is === "look") look();
    if (asked.is === "looked") looked();
    if (asked.is === "left" && searched !== null) focus.leave();
    if (asked.is === "done") done(asked.hadKeyboard);
  };
  window.addEventListener(FIND_EVENT, hear);

  return {
    /**
     * Lets the document that scrolls in `pane` be searched, until the answered stop. The bar opens over
     * it at once where the person asked for that before it came, and hasn't gone elsewhere since.
     */
    offer(pane: HTMLElement): () => void {
      offered = pane;
      const { activeElement, body } = document;
      const isThere = [askedIn, body].includes(activeElement) || pane.contains(activeElement);
      if (askedIn !== null && isThere) open();
      askedIn = null;
      return () => {
        if (searched?.pane === pane) close();
        if (offered === pane) offered = null;
      };
    },
    /** Opens the bar over the document, or goes back to it. One still to come has it as it comes. */
    open,
    /** Says that a document is there or will be, until the answered stop. */
    expect(): () => void {
      expected += 1;
      return () => {
        expected -= 1;
        // What is drawn in its place may go on waiting for the same one.
        queueMicrotask(() => {
          if (expected > 0 || askedIn === null) return;
          askedIn = null;
          console.error(
            "The bar that finds words didn't open: the document it was asked for never came.",
          );
        });
      };
    },
    /** Whether an app that can search holds the page. */
    canFind: () => canFind,
    subscribe: (listener: () => void) => {
      listeners.add(listener);
      return () => void listeners.delete(listener);
    },
    stop() {
      end();
      window.removeEventListener(FIND_EVENT, hear);
    },
  };
}

export type PageFinder = ReturnType<typeof pageFinder>;

/** The page's own; none in a story or a test that draws a document alone. */
let finder: PageFinder | null = null;

/** Hears the desktop app, until the returned stop. Before the page is loaded, as the app asks then. */
export function followFinds(): () => void {
  const own = pageFinder(window);
  finder = own;
  return () => {
    own.stop();
    finder = null;
  };
}

const NEVER = () => nothing;
const NO = () => false;

/**
 * Lets the document in `region`'s scroll pane be searched in the desktop app, by the key and from
 * Go to. `of` says which document it is, as another one ends the search; null while there is none.
 * `isComing` says that there will be one, so that a press before it is there isn't lost.
 */
export function useFindable(
  region: RefObject<Element | null>,
  of: string | null,
  isComing: boolean,
): void {
  const canFind = useSyncExternalStore(finder?.subscribe ?? NEVER, finder?.canFind ?? NO);
  const isFindable = canFind && (of !== null || isComing);
  useEffect(() => {
    const pane = of === null || region.current === null ? null : scrollPaneIn(region.current);
    return pane === null ? undefined : finder?.offer(pane);
  }, [region, of]);
  useAppKey("page.find", isFindable ? finder?.open : undefined);
  useEffect(() => {
    if (!isFindable || finder === null || isApple(navigator.userAgent)) return undefined;
    const stops = [listenForCtrlF(PAGE, finder.open), answerAsked(window, () => CTRL_F_PRESSES)];
    return () => {
      for (const stop of stops) stop();
    };
  }, [isFindable]);
  useEffect(() => (isFindable ? finder?.expect() : undefined), [isFindable]);
}
