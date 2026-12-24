import { wantsKeyBar } from "../terminal/bar-keys.ts";
import { inTerminal, terminalInput } from "../terminal/focus.ts";
import { behindModal } from "./keys/listen.ts";
import type { Route } from "./routes.ts";

/** How long a terminal may take to be drawn and still be given focus. */
const DRAWN_WITHIN_MS = 10_000;

/** The person's presses so far, of a key or a pointer, a held key's repeats not among them. */
let count = 0;
/** Whether the last press was a finger's. */
let touched = false;
/** The keys down now, and those kept from terminals, by code. */
const down = new Set<string>();
const kept = new Set<string>();
let giveUp = () => {};

/** A point in the person's presses, for `focusTerminal` to be asked from once an answer comes. */
export const pressesNow = (): number => count;

/** Whether opening something puts focus in its terminal: a finger's press would raise a keyboard. */
export const opensFocused = (): boolean =>
  !touched &&
  !wantsKeyBar({
    coarse: matchMedia("(pointer: coarse)").matches,
    maxTouchPoints: navigator.maxTouchPoints,
    userAgent: navigator.userAgent,
  });

function press() {
  count += 1;
  giveUp();
}

function keyDown({ code, repeat }: KeyboardEvent) {
  down.add(code);
  if (repeat) return;
  press();
  touched = false;
  if (inTerminal(document.activeElement)) kept.delete(code);
  else kept.add(code);
}

function keyUp({ code }: KeyboardEvent) {
  down.delete(code);
  kept.delete(code);
}

function pointerDown({ pointerType }: PointerEvent) {
  press();
  touched = pointerType === "touch";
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
 */
export function followPresses(): () => void {
  const following = new AbortController();
  const how = { capture: true, signal: following.signal };
  window.addEventListener("keydown", keyDown, how);
  window.addEventListener("keyup", keyUp, how);
  window.addEventListener("pointerdown", pointerDown, how);
  // Not in the window's capture, where the app's own keys are taken: held, those go on.
  document.addEventListener("keydown", keep, how);
  document.addEventListener("keypress", keep, how);
  return () => {
    giveUp();
    following.abort();
    down.clear();
    kept.clear();
  };
}

export interface FocusAsk {
  /** The presses at the person's own: any since means they have gone on to something else. */
  readonly since?: number;
  /** Whether a touch device's terminal takes focus too, as for someone typing already. */
  readonly onTouch?: boolean;
}

/**
 * Puts focus in the terminal whose input `find` gives, once it is drawn and no dialog or menu holds
 * the page. A press, a move to another page or the next ask gives it up.
 */
export function focusTerminal(
  find: () => HTMLElement | null,
  { since = count, onTouch = false }: FocusAsk = {},
): void {
  if (since !== count || !(onTouch || opensFocused())) return;
  giveUp();
  for (const code of down) kept.add(code);
  const path = window.location.pathname;
  const giving = new AbortController();
  const stop = () => giving.abort();
  const look = () => {
    if (behindModal(document.getElementById("root"))) return;
    const input = find();
    input?.focus({ preventScroll: true });
    if (input !== null && document.activeElement === input) stop();
  };
  const drawn = new MutationObserver(look);
  const late = setTimeout(stop, DRAWN_WITHIN_MS);
  giving.signal.addEventListener("abort", () => {
    drawn.disconnect();
    clearTimeout(late);
  });
  const moved = () => {
    if (window.location.pathname !== path) stop();
  };
  window.addEventListener("popstate", moved, { signal: giving.signal });
  giveUp = stop;
  drawn.observe(document.body, {
    childList: true,
    subtree: true,
    attributeFilter: ["aria-hidden", "inert"],
  });
  look();
}

/** The input of the terminal of `id`, or null while it isn't drawn. */
export function inputOf(id: string): HTMLElement | null {
  const host = document.querySelector(`.terminal-host[data-terminal-id="${CSS.escape(id)}"]`);
  return host && terminalInput(host);
}

/** The input of the terminal `route` opens: an agent's own, or the shell its tabs show. */
function inputAt(route: Route): HTMLElement | null {
  if (route.name === "shell") return inputOf(route.id);
  if (route.name !== "agent") return null;
  const room = document.querySelector(`.agent-room[data-agent="${CSS.escape(route.id)}"]`);
  const pane = room?.querySelector(".docked-room-main, .agent-tabs");
  return pane ? terminalInput(pane) : null;
}

/** Puts focus in the terminal of `route`, the page's own, or in its first where that has none. */
export function focusHere(route: Route, ask?: FocusAsk): void {
  focusTerminal(() => inputAt(route) ?? terminalInput(document), ask);
}

/** Puts focus in the terminal of the agent or shell `route` opens; another route has none. */
export function focusOpened(route: Route, ask?: FocusAsk): void {
  if (route.name === "agent" || route.name === "shell") focusTerminal(() => inputAt(route), ask);
}
