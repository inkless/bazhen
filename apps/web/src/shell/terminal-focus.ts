import { inTerminal, terminalInput } from "../terminal/focus.ts";
import { behindModal } from "./keys/listen.ts";
import { type Route, placeAt } from "./routes.ts";
import {
  type TypeAhead,
  followTyping,
  keepsCtrlKey,
  keepsKey,
  landTypeAhead,
  letGo,
  stopTypeAhead,
  typeAhead,
} from "./type-ahead.ts";

/** How long a terminal may take to be drawn and still be given focus. */
const DRAWN_WITHIN_MS = 10_000;

/** The person's presses so far, of a key or a pointer, a held key's repeats not among them. */
let count = 0;
/** What the last of them was, of whatever key. */
let last: "key" | "pointer" | null = null;
/** The keys down now, and those kept from terminals, by code. */
const down = new Set<string>();
const kept = new Set<string>();
let giveUp = () => {};

/** A point in the person's presses, for `focusTerminal` to be asked from once an answer comes. */
export const pressesNow = (): number => count;

/**
 * What the person's last press on the page was; null before any. It says whether they are at the keys,
 * which decides where the cursor goes and whether it is seen. The browser's `:focus-visible` can't: a
 * key with Cmd or Ctrl doesn't count for it after a click. The focus ring asks something else, whether
 * a key that steps has moved focus, and follows that itself (`followFocusRing`).
 */
export const lastPress = (): "key" | "pointer" | null => last;

/** Keeps what is typed from now on for the shell this press opens: see `typeAhead`. */
export const typeForShell = (): TypeAhead => typeAhead(down);

function pointed() {
  last = "pointer";
  press();
}

function press() {
  count += 1;
  stopTypeAhead();
  giveUp();
}

function keyDown(event: KeyboardEvent) {
  const { code, repeat } = event;
  last = "key";
  const isKept = keepsKey(event);
  down.add(code);
  if (isKept || repeat) return;
  press();
  if (inTerminal(document.activeElement)) kept.delete(code);
  else kept.add(code);
}

function keyUp({ code }: KeyboardEvent) {
  down.delete(code);
  kept.delete(code);
  letGo(code);
}

function keep(event: KeyboardEvent) {
  if (!kept.has(event.code) || !inTerminal(document.activeElement)) return;
  event.preventDefault();
  event.stopImmediatePropagation();
}

/**
 * Follows the page's presses, until the returned stop. It is called before anything else listens,
 * so that a press gives up the focus asked for before it, and not what the press itself asks for.
 *
 * A key pressed outside a terminal, or down as focus is asked for, never reaches one: neither its
 * keypress nor its repeats, which would answer an agent's question. That lasts until it is let go,
 * or pressed anew in a terminal, as a Mac says no keyup of a key let go while Cmd is down.
 *
 * What is typed for a shell that is being opened is no press: it waits for that shell's terminal.
 */
export function followPresses(): () => void {
  const following = new AbortController();
  const how = { capture: true, signal: following.signal };
  window.addEventListener("keydown", keyDown, how);
  window.addEventListener("keyup", keyUp, how);
  window.addEventListener("pointerdown", pointed, how);
  followTyping(following.signal);
  // Not in the window's capture, where the app's own keys are taken: held, those go on.
  document.addEventListener("keydown", keepsCtrlKey, how);
  document.addEventListener("keydown", keep, how);
  document.addEventListener("keypress", keep, how);
  return () => {
    giveUp();
    stopTypeAhead();
    following.abort();
    last = null;
    down.clear();
    kept.clear();
  };
}

export interface FocusAsk {
  /** The presses at the person's own: any since means they have gone on to something else. */
  readonly since?: number;
}

/**
 * Puts focus in the terminal whose input `find` gives, once it is drawn and no dialog or menu holds
 * the page. A press, a move to another page or the next ask gives it up.
 */
export function focusTerminal(
  find: () => HTMLElement | null,
  { since = count }: FocusAsk = {},
): void {
  if (since !== count) return;
  giveUp();
  for (const code of down) kept.add(code);
  const place = placeAt(window.location.pathname);
  const giving = new AbortController();
  const stop = () => giving.abort();
  const look = () => {
    if (behindModal(document.getElementById("root"))) return;
    const input = find();
    input?.focus({ preventScroll: true });
    if (input === null || document.activeElement !== input) return;
    stop();
    landTypeAhead(input);
  };
  const drawn = new MutationObserver(look);
  const late = setTimeout(stop, DRAWN_WITHIN_MS);
  giving.signal.addEventListener("abort", () => {
    drawn.disconnect();
    clearTimeout(late);
  });
  const moved = () => {
    if (placeAt(window.location.pathname) !== place) stop();
  };
  window.addEventListener("popstate", moved, { signal: giving.signal });
  giveUp = stop;
  drawn.observe(document.body, {
    childList: true,
    subtree: true,
    attributeFilter: ["aria-hidden", "inert", "data-full"],
  });
  look();
}

/** The input of the terminal of `id`, or null while it isn't drawn. */
export function inputOf(id: string): HTMLElement | null {
  const host = document.querySelector(`.terminal-host[data-terminal-id="${CSS.escape(id)}"]`);
  return host && terminalInput(host);
}

/** Puts the cursor in the search field of `page`, once it is drawn, with what is typed there picked. */
export function focusSearchOf(page: "notebook" | "tasks"): void {
  focusTerminal(() => {
    const field = document.querySelector<HTMLInputElement>(
      `.list-page[data-page="${page}"] .search-input`,
    );
    field?.select();
    return field;
  });
}

/** The input of the terminal `route` opens: an agent's own, or the shell its tabs show. */
export function terminalAt(route: Route): HTMLElement | null {
  if (route.name === "shell") return inputOf(route.id);
  if (route.name !== "agent") return null;
  const room = document.querySelector(`.agent-room[data-agent="${CSS.escape(route.id)}"]`);
  const pane = room?.querySelector(".docked-room-main, .agent-tabs");
  return pane ? terminalInput(pane) : null;
}

/** Puts focus in the terminal of `route`, the page's own, or in its first where that has none. */
export function focusHere(route: Route): void {
  focusTerminal(() => terminalAt(route) ?? terminalInput(document));
}

/**
 * Puts focus in the terminal of the agent or shell `route` opens; another route has none, and a file
 * open beside an agent's terminal takes focus itself.
 */
export function focusOpened(route: Route, ask?: FocusAsk): void {
  if (route.name === "agent" && route.file !== undefined) return;
  if (route.name === "agent") focusTerminal(() => terminalAt(route), ask);
  // One asked for before now has what was typed since, or is one that nothing is kept for.
  if (route.name === "shell") focusShell(route.id, ask);
}

/**
 * Puts focus in the terminal of the shell of `id`, with what is typed until then where the person
 * goes to it now.
 */
export function focusShell(id: string, ask: FocusAsk = {}): void {
  const typed = ask.since === undefined ? typeForShell() : null;
  typed?.for(id);
  focusTerminal(() => {
    const input = inputOf(id);
    // Shown without its terminal, it has nothing to type in.
    const bare = `.shell-well[data-shell-id="${CSS.escape(id)}"]`;
    if (input === null && document.querySelector(bare) !== null) typed?.stop();
    return input;
  }, ask);
}
