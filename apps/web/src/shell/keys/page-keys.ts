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

const STEPS: Readonly<Record<string, -1 | 1>> = {
  ArrowLeft: -1,
  ArrowRight: 1,
  BracketLeft: -1,
  BracketRight: 1,
};

/** The step a browser takes on `event`: Cmd+[ and ] on Apple's platforms, Alt+Left and Right elsewhere. */
function stepOf({ code, altKey, ctrlKey, metaKey, shiftKey }: PressEvent, apple: boolean) {
  const isHeld = apple ? metaKey && !altKey : altKey && !metaKey;
  if (!isHeld || ctrlKey || shiftKey || code.startsWith("Bracket") !== apple) return undefined;
  return Object.hasOwn(STEPS, code) ? STEPS[code] : undefined;
}

/**
 * Takes the page back and forward on the keys a browser does, and returns the stop, for the desktop
 * window, which has none. Alt with an arrow is left to a terminal or a field with focus, as shells
 * move by words with it; no program is sent Cmd. It is left while a modal is open too.
 */
export function listenForSteps(
  page: AppKeyPage,
  apple: boolean,
  step: (by: -1 | 1) => void,
): () => void {
  const down = (event: Event) => {
    if (!isPress(event) || event.defaultPrevented || event.repeat || page.modalOpen()) return;
    const by = stepOf(event, apple);
    if (by === undefined || (!apple && typesText(page.activeElement()))) return;
    event.preventDefault();
    step(by);
  };
  page.window.addEventListener("keydown", down);
  return () => page.window.removeEventListener("keydown", down);
}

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
