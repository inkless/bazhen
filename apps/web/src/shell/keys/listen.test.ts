// @vitest-environment happy-dom
import { describe, expect, it } from "vitest";
import { appKeyHandlers, behindModal, listenForAppKeys } from "./listen.ts";
import type { Focused } from "./match.ts";
import { DEFAULT_BINDINGS, defaultBindings } from "./table.ts";

/** A keydown off a Mac, as the browser makes it. */
const keydown = (
  key: string,
  code: string,
  held: { ctrl?: boolean; shift?: boolean } = {},
  repeat = false,
) =>
  Object.assign(new Event("keydown", { cancelable: true }), {
    key,
    code,
    repeat,
    ctrlKey: held.ctrl === true,
    shiftKey: held.shift === true,
    altKey: false,
    metaKey: false,
    isComposing: false,
    keyCode: 0,
  });

const MOD_I = () => keydown("I", "KeyI", { ctrl: true, shift: true });
const QUESTION = () => keydown("?", "Slash", { shift: true });

const field: Focused = { matches: () => true };
const button: Focused = { matches: () => false };

/** The page's window, its focus, and what each action did. */
function page(focused: Focused | null = null, modal = { open: false }) {
  const window = new EventTarget();
  const done: string[] = [];
  const handlers = appKeyHandlers(() => {});
  for (const action of ["needs-you", "shortcuts", "fleet.toggle"]) {
    handlers.register(action, () => done.push(action));
  }
  const stop = listenForAppKeys(
    { window, activeElement: () => focused, modalOpen: () => modal.open },
    handlers,
    () => DEFAULT_BINDINGS,
    false,
  );
  return { window, done, handlers, stop };
}

/** Whether the app takes Mod+↓, bound to the next agent, wherever the page's focus is. */
function takesModDown() {
  const window = new EventTarget();
  const handlers = appKeyHandlers(() => {});
  handlers.register("agent.next", () => {});
  listenForAppKeys(
    { window, activeElement: () => document.activeElement, modalOpen: () => false },
    handlers,
    () => [{ action: "agent.next", chords: ["mod+arrowdown"] }],
    false,
  );
  const event = keydown("ArrowDown", "ArrowDown", { ctrl: true, shift: true });
  window.dispatchEvent(event);
  return event.defaultPrevented;
}

describe("listenForAppKeys", () => {
  it("does what a key is bound to, and keeps the key from the rest of the page", () => {
    const { window, done } = page();
    const event = MOD_I();
    window.dispatchEvent(event);
    expect(done).toEqual(["needs-you"]);
    expect([event.defaultPrevented, event.cancelBubble]).toEqual([true, true]);
  });

  it("leaves alone a key bound to nothing, and one whose action nothing does now", () => {
    const { window, done } = page();
    const unbound = keydown("X", "KeyX", { ctrl: true, shift: true });
    const unhandled = keydown("E", "KeyE", { ctrl: true, shift: true });
    window.dispatchEvent(unbound);
    window.dispatchEvent(unhandled);
    expect(done).toEqual([]);
    expect([unbound, unhandled].map((e) => [e.defaultPrevented, e.cancelBubble])).toEqual([
      [false, false],
      [false, false],
    ]);
  });

  it("leaves a key another listener has already taken", () => {
    const { window, done } = page();
    const taken = MOD_I();
    taken.preventDefault();
    window.dispatchEvent(taken);
    expect(done).toEqual([]);
    expect(taken.cancelBubble).toBe(false);
  });

  it("does a toggle once however long its key is held", () => {
    const { window, done } = page();
    const held = MOD_I();
    window.dispatchEvent(held);
    const again = Object.assign(MOD_I(), { repeat: true });
    window.dispatchEvent(again);
    expect(done).toEqual(["needs-you"]);
    // A held toggle's repeats are still the app's, so a terminal isn't sent them either.
    expect(again.defaultPrevented).toBe(true);
  });

  it("takes a typed key only where focus doesn't type text", () => {
    const outside = page(button);
    outside.window.dispatchEvent(QUESTION());
    const typing = page(field);
    const typed = QUESTION();
    typing.window.dispatchEvent(typed);
    expect([outside.done, typing.done, typed.defaultPrevented]).toEqual([["shortcuts"], [], false]);
  });

  it("leaves Mod with an arrow to a textarea, whose caret it moves, but not to a terminal", () => {
    const textarea = document.body.appendChild(document.createElement("textarea"));
    const taken = ["", "xterm-helper-textarea"].map((className) => {
      textarea.className = className;
      textarea.focus();
      return takesModDown();
    });
    textarea.remove();
    expect(taken).toEqual([false, true]);
  });

  it("does nothing once stopped", () => {
    const { window, done, stop } = page();
    stop();
    window.dispatchEvent(MOD_I());
    expect(done).toEqual([]);
  });
});

describe("listenForAppKeys in the desktop window on Linux", () => {
  it("takes Alt with a digit or K, and Mod with the comma, from a terminal", () => {
    const window = new EventTarget();
    const done: string[] = [];
    const handlers = appKeyHandlers(() => {});
    for (const action of ["project.2", "goto", "settings"]) {
      handlers.register(action, () => done.push(action));
    }
    listenForAppKeys(
      { window, activeElement: () => field, modalOpen: () => false },
      handlers,
      () => defaultBindings(false, true),
      false,
    );
    const presses = [
      Object.assign(keydown("2", "Digit2"), { altKey: true }),
      Object.assign(keydown("k", "KeyK"), { altKey: true }),
      keydown("<", "Comma", { ctrl: true, shift: true }),
    ];
    for (const event of presses) window.dispatchEvent(event);
    expect(done).toEqual(["project.2", "goto", "settings"]);
    expect(presses.map((e) => [e.defaultPrevented, e.cancelBubble])).toEqual([
      [true, true],
      [true, true],
      [true, true],
    ]);
  });
});

describe("listenForAppKeys under a modal", () => {
  it("does nothing behind an open modal and leaves the key to it, then answers once it closes", () => {
    const modal = { open: true };
    const { window, done } = page(null, modal);
    const held = MOD_I();
    window.dispatchEvent(held);
    expect([done, held.defaultPrevented]).toEqual([[], false]);
    modal.open = false;
    window.dispatchEvent(MOD_I());
    expect(done).toEqual(["needs-you"]);
  });

  it("answers the key a modal registered to close it, and only that one", () => {
    const { window, done, handlers } = page(null, { open: true });
    handlers.register("shortcuts", () => done.push("closed"), true);
    const own = keydown("?", "Slash", { ctrl: true, shift: true });
    const other = MOD_I();
    window.dispatchEvent(own);
    window.dispatchEvent(other);
    expect([done, own.defaultPrevented, other.defaultPrevented]).toEqual([["closed"], true, false]);
  });
});

/** The app's root, inert or not, with its aria-hidden. */
const root = (inert: boolean, hidden: string | null) => ({ inert, getAttribute: () => hidden });

describe("behindModal", () => {
  it("reads a modal open from a root made inert, or hidden where inert isn't", () => {
    expect([
      behindModal(root(true, null)),
      behindModal(root(false, "true")),
      behindModal(root(false, null)),
      behindModal(root(false, "false")),
      behindModal(null),
    ]).toEqual([true, true, false, false, false]);
  });
});

describe("appKeyHandlers", () => {
  it("reports an action handled twice at once, once, and runs the later handler", () => {
    const reports: string[] = [];
    const handlers = appKeyHandlers((problem) => reports.push(problem));
    const ran: string[] = [];
    handlers.register("fleet.toggle", () => ran.push("first"));
    handlers.register("fleet.toggle", () => ran.push("second"));
    handlers.register("fleet.toggle", () => ran.push("third"));
    handlers.handler("fleet.toggle")?.();
    expect(ran).toEqual(["third"]);
    expect(reports).toEqual(['Two parts of the app handle the app key "fleet.toggle" at once.']);
  });

  it("drops a handler once unregistered, back to the one before it, then to none", () => {
    const handlers = appKeyHandlers(() => {});
    const ran: string[] = [];
    const first = handlers.register("details.toggle", () => ran.push("first"));
    const second = handlers.register("details.toggle", () => ran.push("second"));
    second();
    handlers.handler("details.toggle")?.();
    first();
    expect([ran, handlers.handler("details.toggle")]).toEqual([["first"], undefined]);
  });

  it("tells a subscriber each time a handler comes or goes, until it leaves", () => {
    const handlers = appKeyHandlers(() => {});
    let told = 0;
    const leave = handlers.subscribe(() => (told += 1));
    const unregister = handlers.register("shortcuts", () => {});
    unregister();
    leave();
    handlers.register("shortcuts", () => {});
    expect(told).toBe(2);
  });
});
