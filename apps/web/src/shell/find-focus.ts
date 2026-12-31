import { giveFocusBack } from "../terminal/take-on-focus.ts";
import { behindModal } from "./keys/listen.ts";

/** What of the page's root changes as a dialog comes over it, and goes. */
export const COVERED = { attributeFilter: ["inert", "aria-hidden"] };

/**
 * Runs `run` once no dialog is over `root`, and the one that went has given the focus back, a frame
 * after: Go to is still there as it does what was picked in it.
 */
export function onceFree(root: HTMLElement | null, run: () => void): void {
  if (root === null) return;
  const covers = new MutationObserver(() => {
    if (behindModal(root)) return;
    covers.disconnect();
    requestAnimationFrame(() => requestAnimationFrame(run));
  });
  covers.observe(root, COVERED);
}

/**
 * The focus of the page while the keyboard goes to the bar that finds words, and back. All that has to
 * do with it is here: what had it, that it lets go, and when it gets it again.
 */
export function findFocus(window: Window) {
  const { document } = window;
  /** What the person was in last, before the bar. */
  let from: HTMLElement | null = null;

  /** Whether nothing has it but the document in `pane`, in whose frame a search leaves it. */
  const isFree = (pane: Element) =>
    document.activeElement === document.body || pane.contains(document.activeElement);

  return {
    /**
     * The person goes from the page to the bar. What has the focus lets go of it, or it would come back
     * with the keyboard by itself, as if the person turned to it anew.
     */
    leave() {
      const { activeElement } = document;
      if (!(activeElement instanceof HTMLElement) || activeElement === document.body) return;
      from = activeElement;
      from.blur();
    },
    /** The person stays where they are now. */
    stay() {
      from = null;
    },
    /** Gives it back to what had it, or to the document in `pane` where that is gone. */
    giveBack(pane: HTMLElement) {
      const to = from?.isConnected === true ? from : pane;
      from = null;
      const give = () => {
        const root = document.getElementById("root");
        // Go to can be opened from the bar, and gives the focus back to nothing as it goes.
        if (behindModal(root)) onceFree(root, give);
        else if (to.isConnected && isFree(pane)) giveFocusBack(to);
      };
      if (document.hasFocus()) give();
      else window.addEventListener("focus", give, { once: true });
    },
    /**
     * Keeps it over a search of `pane`, which has all else out of reach: the person may have gone to a
     * terminal while the typing in the bar rested. They turned to it themselves, so it is given
     * plainly. Answers what ends that.
     */
    hold(pane: HTMLElement): () => void {
      const held = document.hasFocus() ? document.activeElement : null;
      return () => {
        if (!(held instanceof HTMLElement) || !held.isConnected || pane.contains(held)) return;
        if (document.hasFocus() && isFree(pane)) held.focus({ preventScroll: true });
      };
    },
  };
}
