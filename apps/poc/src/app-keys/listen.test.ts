import { describe, expect, it } from "vitest";
import { appKeyHandlers, behindModal, listenForAppKeys } from "./listen.ts";
import type { Focused } from "./match.ts";
import { DEFAULT_BINDINGS } from "./table.ts";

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
const MOD_DOWN = (repeat = false) =>
  keydown("ArrowDown", "ArrowDown", { ctrl: true, shift: true }, repeat);
const QUESTION = () => keydown("?", "Slash", { shift: true });

const field: Focused = { matches: () => true };
const button: Focused = { matches: () => false };

/** The page's window, its focus, and what each action did. */
function page(focused: Focused | null = null, modal = { open: false }) {
  const window = new EventTarget();
  const done: string[] = [];
  const handlers = appKeyHandlers(() => {});
  for (const action of ["needs-you", "agent.next", "shortcuts", "dock.toggle"]) {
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
    const unhandled = keydown("O", "KeyO", { ctrl: true, shift: true });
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

  it("steps on while a step's key is held, and does a toggle once however long it is held", () => {
    const { window, done } = page();
    for (const repeat of [false, true, true]) window.dispatchEvent(MOD_DOWN(repeat));
    const held = MOD_I();
    window.dispatchEvent(held);
    const again = Object.assign(MOD_I(), { repeat: true });
    window.dispatchEvent(again);
    expect(done).toEqual(["agent.next", "agent.next", "agent.next", "needs-you"]);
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

  it("does nothing once stopped", () => {
    const { window, done, stop } = page();
    stop();
    window.dispatchEvent(MOD_I());
    expect(done).toEqual([]);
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
    handlers.register("dock.toggle", () => ran.push("first"));
    handlers.register("dock.toggle", () => ran.push("second"));
    handlers.register("dock.toggle", () => ran.push("third"));
    handlers.handler("dock.toggle")?.();
    expect(ran).toEqual(["third"]);
    expect(reports).toEqual(['Two parts of the app handle the app key "dock.toggle" at once.']);
  });

  it("drops a handler once unregistered, back to the one before it, then to none", () => {
    const handlers = appKeyHandlers(() => {});
    const ran: string[] = [];
    const first = handlers.register("shell.new", () => ran.push("first"));
    const second = handlers.register("shell.new", () => ran.push("second"));
    second();
    handlers.handler("shell.new")?.();
    first();
    expect([ran, handlers.handler("shell.new")]).toEqual([["first"], undefined]);
  });
});
