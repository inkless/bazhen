// @vitest-environment happy-dom
import { afterEach, beforeEach, describe, expect, it } from "vitest";
import { followFocusRing } from "./focus-ring.ts";

const root = document.documentElement;
let stop = () => {};
let first: HTMLButtonElement;
let second: HTMLButtonElement;

beforeEach(() => {
  stop = followFocusRing({ window, root });
  first = document.body.appendChild(document.createElement("button"));
  second = document.body.appendChild(document.createElement("button"));
});
afterEach(() => {
  stop();
  document.body.replaceChildren();
});

const send = (type: string, key: string, more: KeyboardEventInit = {}) =>
  (document.activeElement ?? document.body).dispatchEvent(
    new KeyboardEvent(type, { key, bubbles: true, cancelable: true, ...more }),
  );

/** Presses `key` and, while it is down, moves focus as what heard it would. */
function press(key: string, to?: HTMLElement, more?: KeyboardEventInit) {
  send("keydown", key, more);
  to?.focus();
  send("keyup", key, more);
}

const point = () => window.dispatchEvent(new PointerEvent("pointerdown"));
const drawn = () => root.hasAttribute("data-focus-ring");

describe("followFocusRing", () => {
  it.each(["Tab", "ArrowDown", "ArrowUp", "ArrowLeft", "ArrowRight", "Home", "End", "j", "k"])(
    "draws the ring once %s has moved focus",
    (key) => {
      first.focus();
      const before = drawn();
      press(key, second);
      expect([before, drawn()]).toEqual([false, true]);
    },
  );

  it("draws it for Shift+Tab", () => {
    press("Tab", second, { shiftKey: true });
    expect(drawn()).toBe(true);
  });

  it.each([
    ["Enter", {}],
    ["Escape", {}],
    ["2", { altKey: true }],
    ["ArrowDown", { ctrlKey: true, altKey: true }],
  ])("doesn't draw it as %s %o moves focus", (key, more) => {
    press(key, second, more);
    press("Tab", first);
    expect(drawn()).toBe(true);
    point();
    press(key, second, more);
    expect(drawn()).toBe(false);
  });

  it("doesn't draw it for a Tab that moves nothing, as in a terminal, nor for focus moved later", () => {
    press("Tab");
    second.focus();
    const later = drawn();
    press("Tab", first);
    expect([later, drawn()]).toEqual([false, true]);
  });

  it("keeps it through Enter and Escape, and as focus moves by itself", () => {
    press("Tab", first);
    press("Enter", second);
    press("Escape", first);
    second.focus();
    expect(drawn()).toBe(true);
  });

  it.each([
    ["a click", point],
    ["a shortcut", () => press("k", undefined, { metaKey: true })],
  ])("takes it off at %s", (_, act) => {
    press("Tab", first);
    const before = drawn();
    act();
    expect([before, drawn()]).toEqual([true, false]);
  });

  it("keeps it while a modifier alone is down", () => {
    press("Tab", first);
    press("Control", undefined, { ctrlKey: true });
    expect(drawn()).toBe(true);
  });

  it("takes it off, and follows nothing more, once stopped", () => {
    press("Tab", first);
    const before = drawn();
    stop();
    const stopped = drawn();
    press("Tab", second);
    expect([before, stopped, drawn()]).toEqual([true, false, false]);
  });
});
