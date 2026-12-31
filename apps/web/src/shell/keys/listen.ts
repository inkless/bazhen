import type { AppKey } from "@bazhen/protocol/web";
import { type AppKeyEvent, editsField, type Focused, matchAppKey, typesText } from "./match.ts";
import { REPEATING } from "./table.ts";

/** What each action does now, from the part of the app that can do it. */
export interface AppKeyHandlers {
  /**
   * Makes `handler` what `action`'s key does, until the answered function is called. `inModal` says
   * it answers while a modal is open too: the modal's own key, which closes it.
   */
  register(action: string, handler: () => void, inModal?: boolean): () => void;
  handler(action: string): (() => void) | undefined;
  /** Whether `action`'s handler answers while a modal is open. */
  inModal(action: string): boolean;
  /** Calls `listener` whenever a handler is registered or unregistered, until the answer is called. */
  subscribe(listener: () => void): () => void;
}

/**
 * Handlers, one per action at a time. A second registered while the first still is says two parts
 * of the app think the key is theirs; `report` is told, once for each action, and the later wins
 * until it is unregistered.
 */
export function appKeyHandlers(report: (problem: string) => void): AppKeyHandlers {
  const registered = new Map<string, { readonly run: () => void; readonly inModal: boolean }[]>();
  const reported = new Set<string>();
  const listeners = new Set<() => void>();
  const changed = () => {
    for (const listener of listeners) listener();
  };
  return {
    register(action, handler, inModal = false) {
      const entry = { run: handler, inModal };
      const stack = registered.get(action) ?? [];
      if (stack.length > 0 && !reported.has(action)) {
        reported.add(action);
        report(`Two parts of the app handle the app key "${action}" at once.`);
      }
      registered.set(action, [...stack, entry]);
      changed();
      return () => {
        const left = (registered.get(action) ?? []).filter((e) => e !== entry);
        if (left.length === 0) registered.delete(action);
        else registered.set(action, left);
        changed();
      };
    },
    handler: (action) => registered.get(action)?.at(-1)?.run,
    inModal: (action) => registered.get(action)?.at(-1)?.inModal === true,
    subscribe(listener) {
      listeners.add(listener);
      return () => {
        listeners.delete(listener);
      };
    },
  };
}

/** A keydown as the app's keys read it. */
interface PressEvent extends Event, AppKeyEvent {
  readonly repeat: boolean;
}

const isPress = (event: Event): event is PressEvent => "key" in event && "code" in event;

/** The page, as far as its app keys go. */
export interface AppKeyPage {
  readonly window: EventTarget;
  activeElement(): Focused | null;
  /** Whether a modal (a dialog, a sheet, a confirm) holds the page, so the app behind it waits. */
  modalOpen(): boolean;
}

/** The part of the app's root a modal marks: React Aria makes it inert, or hidden where inert isn't. */
export interface AppRoot {
  readonly inert: boolean;
  getAttribute(name: string): string | null;
}

/**
 * Whether a modal holds the page: React Aria hides everything outside an open modal from the
 * keyboard and screen readers, and the app's root is outside it, as a modal is drawn beside it.
 */
export const behindModal = (root: AppRoot | null): boolean =>
  root !== null && (root.inert || root.getAttribute("aria-hidden") === "true");

/** The page itself. */
export const PAGE: AppKeyPage = {
  get window() {
    return window;
  },
  activeElement: () => document.activeElement,
  modalOpen: () => behindModal(document.getElementById("root")),
};

/**
 * Does what a key pressed anywhere on the page is bound to, and returns the stop. It listens in
 * the window's capture, before xterm.js or React Aria, so a terminal's program is sent nothing for
 * a key the app took; a key the app has no handler for now goes on as if unbound. A key another
 * listener has already taken is left to it, and while a modal is open every key is the modal's
 * but the one that closes it, as the key that opened a sheet closes it.
 */
export function listenForAppKeys(
  page: AppKeyPage,
  handlers: AppKeyHandlers,
  bindings: () => readonly AppKey[],
  apple: boolean,
): () => void {
  const key = (event: Event) => {
    if (!isPress(event) || event.defaultPrevented) return;
    if (editsField(event, page.activeElement())) return;
    const typing = typesText(page.activeElement());
    const action = matchAppKey(event, bindings(), apple, typing);
    const handler = action === null ? undefined : handlers.handler(action);
    if (action === null || handler === undefined) return;
    if (page.modalOpen() && !handlers.inModal(action)) return;
    event.preventDefault();
    event.stopPropagation();
    if (event.repeat && !REPEATING.has(action)) return;
    handler();
  };
  page.window.addEventListener("keydown", key, { capture: true });
  return () => page.window.removeEventListener("keydown", key, { capture: true });
}
