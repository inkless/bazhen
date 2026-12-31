import { inTerminal } from "../../terminal/focus.ts";
import type { AppKeyPage } from "./listen.ts";
import type { Step } from "../steps.ts";
import { type AppKeyEvent, type Focused, typesText } from "./match.ts";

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

const STEPS: Readonly<Record<string, Step>> = { ArrowLeft: -1, ArrowRight: 1 };

/** The presses `listenForSteps` takes, as the desktop app is told of them. */
export const STEP_PRESSES = ["alt+arrowleft", "alt+arrowright"] as const;

/** The step a browser takes on `event` off Apple's platforms. */
function stepOf({ code, altKey, ctrlKey, metaKey, shiftKey }: PressEvent) {
  if (!altKey || ctrlKey || metaKey || shiftKey) return undefined;
  return Object.hasOwn(STEPS, code) ? STEPS[code] : undefined;
}

/**
 * Takes the page back and forward on Alt with Left and Right, as a browser does off Apple's
 * platforms, and returns the stop, for the desktop window, which has none. They are left to a
 * terminal or a field with focus, as shells move by words with them, where Back and Forward's own
 * keys go on. They are left while a modal is open too.
 */
export function listenForSteps(page: AppKeyPage, step: (by: Step) => void): () => void {
  const down = (event: Event) => {
    if (!isPress(event) || event.defaultPrevented || event.repeat || page.modalOpen()) return;
    const by = stepOf(event);
    if (by === undefined || typesText(page.activeElement())) return;
    event.preventDefault();
    step(by);
  };
  page.window.addEventListener("keydown", down);
  return () => page.window.removeEventListener("keydown", down);
}

/** The press `listenForCtrlF` takes, as the desktop app is told of it. */
export const CTRL_F_PRESSES = ["ctrl+KeyF"] as const;

/**
 * Has Ctrl+F do `find`, beside the key that config.toml moves, and returns the stop, for the desktop
 * window off a Mac, where people know it from every other app. In a terminal it stays the shell's.
 */
export function listenForCtrlF(page: AppKeyPage, find: () => void): () => void {
  const down = (event: Event) => {
    if (!isPress(event) || event.defaultPrevented || page.modalOpen()) return;
    const { code, ctrlKey, altKey, shiftKey, metaKey } = event;
    const isCtrlF = code === "KeyF" && ctrlKey && !altKey && !shiftKey && !metaKey;
    if (!isCtrlF || inTerminal(page.activeElement())) return;
    event.preventDefault();
    if (!event.repeat) find();
  };
  page.window.addEventListener("keydown", down);
  return () => page.window.removeEventListener("keydown", down);
}

/** Whether `active` is the search field of Tasks or the Notebook with nothing typed in it to clear. */
const isEmptySearch = (active: Focused | null) =>
  active?.matches(".list-page[data-page] .search-input") === true && active.value === "";

/**
 * Answers the page's own key outside a terminal, and returns the stop: Escape goes back to the
 * terminal. It acts in the window's bubble phase, so a widget that takes the key, as a menu does
 * the Escape that closes it, keeps it. What the page was doing is read as the key goes down, before
 * a widget changes it. A key typed as text, but for one in an empty search field of Tasks or the
 * Notebook, or pressed while a modal is open, is left.
 */
export function listenForPageKeys(page: AppKeyPage, { back }: PageKeysActions): () => void {
  let ours = false;
  const down = (event: Event) => {
    const active = page.activeElement();
    ours =
      isPress(event) &&
      event.key === "Escape" &&
      alone(event) &&
      (!typesText(active) || isEmptySearch(active)) &&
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
