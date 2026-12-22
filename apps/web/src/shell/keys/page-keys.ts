import type { AppKeyPage } from "./listen.ts";
import { type AppKeyEvent, typesText } from "./match.ts";
import type { AppAction } from "./table.ts";

/** Where each key after G goes, as the action whose app key goes there. */
const AFTER_G: Readonly<Record<string, AppAction>> = { n: "needs-you", t: "tasks" };

/** What the page's own keys do. */
export interface PageKeysActions {
  /** Goes where `action`'s app key does. */
  readonly go: (action: AppAction) => void;
  /** Goes back to the terminal, and says whether there was one. */
  readonly back: () => boolean;
  /** Told as G starts to wait for the key after it, and as that wait ends. */
  readonly waits: (waiting: boolean) => void;
}

interface PressEvent extends Event, AppKeyEvent {
  readonly repeat: boolean;
}

const isPress = (event: Event): event is PressEvent => "key" in event && "code" in event;

/** Whether `event` is a key pressed alone and afresh, and not to an IME as it composes. */
const alone = (event: PressEvent) =>
  !(event.ctrlKey || event.altKey || event.metaKey || event.shiftKey) &&
  !(event.repeat || event.isComposing || event.keyCode === 229);

/**
 * Answers the page's own keys outside a terminal, and returns the stop: G then N or T goes where
 * that action's app key does, and Escape goes back to the terminal. G waits for as long as it
 * takes, and any other key, G and Escape among them, only ends the wait as far as these go. It acts
 * in the window's bubble phase, so a widget that takes the key, as a menu does the Escape that
 * closes it, keeps it. What the page was doing is read as the key goes down, before a widget
 * changes it. A key typed as text, or pressed while a modal is open, is left. Caps Lock is ignored.
 */
export function listenForPageKeys(
  page: AppKeyPage,
  { go, back, waits }: PageKeysActions,
): () => void {
  let waiting = false;
  let after = false;
  let ours = false;
  const wait = (on: boolean) => {
    if (on !== waiting) waits(on);
    waiting = on;
  };
  const down = (event: Event) => {
    ours = false;
    if (!isPress(event) || event.repeat) return;
    after = waiting;
    wait(false);
    ours = alone(event) && !typesText(page.activeElement()) && !page.modalOpen();
  };
  const act = (event: Event) => {
    if (!ours || !isPress(event) || event.defaultPrevented) return;
    const key = event.key.toLowerCase();
    if (after) {
      const to = Object.hasOwn(AFTER_G, key) ? AFTER_G[key] : undefined;
      if (to === undefined) return;
      event.preventDefault();
      go(to);
    } else if (key === "g") {
      wait(true);
    } else if (key === "escape" && back()) {
      event.preventDefault();
    }
  };
  page.window.addEventListener("keydown", down, { capture: true });
  page.window.addEventListener("keydown", act);
  return () => {
    page.window.removeEventListener("keydown", down, { capture: true });
    page.window.removeEventListener("keydown", act);
  };
}
