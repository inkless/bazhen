import type { Found } from "./find.ts";
import type { Says } from "./notice.ts";

/** How long the page stays while Bazhen doesn't answer: longer than a restart takes. */
const RESTART_MS = 10_000;
/** A page opened again that stops this soon would only stop once more. */
const SOON_MS = 30_000;

/** What the window does, as `follow` tells it. */
export interface Window {
  open(page: string): void;
  say(what: Says): void;
  /** The time, in milliseconds. */
  now(): number;
}

/** Decides what `window` shows, from what was found last and what became of the page. */
export function follow(window: Window) {
  let shown: string | null = null;
  let said: Says | null = null;
  let openedAt = 0;
  let answeredAt = 0;
  /** Whether the page was opened again after it stopped. */
  let again = false;
  let givenUp = false;

  const say = (what: Says) => {
    shown = null;
    if (said !== what) window.say(what);
    said = what;
  };
  return {
    found(found: Found) {
      if (typeof found === "object") {
        answeredAt = window.now();
        if (givenUp || found.page === shown) return;
        shown = found.page;
        again = said === "stopped";
        said = null;
        openedAt = answeredAt;
        window.open(found.page);
        return;
      }
      if (shown !== null && found === "absent" && window.now() - answeredAt < RESTART_MS) return;
      // Another start of Bazhen may bring a page that works.
      givenUp = false;
      say(found);
    },
    /** Another page was put in the window: Bazhen's is to be opened anew once it is found. */
    left() {
      shown = null;
      said = null;
    },
    /** The page couldn't be loaded. */
    failed() {
      say("absent");
    },
    /** The page's process ended. */
    stopped() {
      givenUp = again && window.now() - openedAt < SOON_MS;
      say(givenUp ? "stopping" : "stopped");
    },
  };
}
