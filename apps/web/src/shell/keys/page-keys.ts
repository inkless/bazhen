import type { AppKeyPage } from "./listen.ts";
import { type AppKeyEvent, typesText } from "./match.ts";

/** What the page's own keys do. */
export interface PageKeysActions {
  /** Goes back to the terminal, and says whether there was one. */
  readonly back: () => boolean;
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
 * Answers the page's own key outside a terminal, and returns the stop: Escape goes back to the
 * terminal. It acts in the window's bubble phase, so a widget that takes the key, as a menu does
 * the Escape that closes it, keeps it. What the page was doing is read as the key goes down, before
 * a widget changes it. A key typed as text, or pressed while a modal is open, is left.
 */
export function listenForPageKeys(page: AppKeyPage, { back }: PageKeysActions): () => void {
  let ours = false;
  const down = (event: Event) => {
    ours =
      isPress(event) &&
      event.key === "Escape" &&
      alone(event) &&
      !typesText(page.activeElement()) &&
      !page.modalOpen();
  };
  const act = (event: Event) => {
    if (ours && !event.defaultPrevented && back()) event.preventDefault();
  };
  page.window.addEventListener("keydown", down, { capture: true });
  page.window.addEventListener("keydown", act);
  return () => {
    page.window.removeEventListener("keydown", down, { capture: true });
    page.window.removeEventListener("keydown", act);
  };
}
