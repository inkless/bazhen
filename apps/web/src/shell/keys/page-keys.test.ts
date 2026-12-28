// @vitest-environment happy-dom
import { afterEach, describe, expect, it } from "vitest";
import type { Focused } from "./match.ts";
import { listenForPageKeys, listenForSteps } from "./page-keys.ts";

interface Held {
  readonly shiftKey?: boolean;
  readonly ctrlKey?: boolean;
  readonly repeat?: boolean;
  readonly isComposing?: boolean;
}

const field: Focused = { matches: () => true };

const stops: (() => void)[] = [];
afterEach(() => {
  for (const stop of stops.splice(0)) stop();
});

/** A page whose keys are heard, what they did, a widget they are pressed in, and its state. */
function open() {
  const widget = document.createElement("div");
  document.body.replaceChildren(widget);
  const done: string[] = [];
  const state = { modal: false, focused: null as Focused | null, terminal: true };
  const stop = listenForPageKeys(
    {
      window,
      activeElement: () => state.focused,
      modalOpen: () => state.modal,
    },
    {
      back: () => {
        if (state.terminal) done.push("terminal");
        return state.terminal;
      },
    },
  );
  stops.push(stop);
  /** Presses `key`, saying whether the page took it from the browser. */
  const press = (key: string, held: Held = {}) => {
    const init = { key, code: "", bubbles: true, cancelable: true, ...held };
    const event = new KeyboardEvent("keydown", init);
    widget.dispatchEvent(event);
    return event.defaultPrevented;
  };
  return { widget, done, state, press };
}

describe("listenForPageKeys", () => {
  it("goes back to the terminal on Escape, and leaves the key to the browser with none", () => {
    const { done, state, press } = open();
    const taken = [press("Escape")];
    state.terminal = false;
    taken.push(press("Escape"));
    expect([done, taken]).toEqual([["terminal"], [true, false]]);
  });

  it("leaves a key typed in a field, held with another, repeated or composing", () => {
    const { done, state, press } = open();
    state.focused = field;
    press("Escape");
    state.focused = null;
    press("Escape", { shiftKey: true });
    press("Escape", { repeat: true });
    press("Escape", { isComposing: true });
    press("Escape", { ctrlKey: true });
    press("Escape");
    expect(done).toEqual(["terminal"]);
  });

  it("leaves every key to an open modal, even one that does nothing with it", () => {
    const { done, state, press } = open();
    state.modal = true;
    const taken = press("Escape");
    state.modal = false;
    press("Escape");
    expect([done, taken]).toEqual([["terminal"], false]);
  });

  it("leaves an Escape another part of the page took, or that closed a field or a modal", () => {
    const { widget, done, state, press } = open();
    widget.addEventListener("keydown", (event) => event.preventDefault(), { once: true });
    press("Escape");
    state.modal = true;
    widget.addEventListener("keydown", () => (state.modal = false), { once: true });
    press("Escape");
    state.focused = field;
    widget.addEventListener("keydown", () => (state.focused = null), { once: true });
    press("Escape");
    press("Escape");
    expect(done).toEqual(["terminal"]);
  });
});

/** Presses the key at `code`, saying whether the page took it. */
const pressAt = (code: string, held: KeyboardEventInit = {}) => {
  const init = { key: "x", code, bubbles: true, cancelable: true, ...held };
  return !document.body.dispatchEvent(new KeyboardEvent("keydown", init));
};

/** The steps a page takes from now on, with `focused` in focus, for Apple's keyboards or not. */
function steps(apple: boolean, focused: Focused | null = null, isModal = false) {
  const done: number[] = [];
  const page = { window, activeElement: () => focused, modalOpen: () => isModal };
  stops.push(listenForSteps(page, apple, (by) => done.push(by)));
  return done;
}

describe("listenForSteps", () => {
  it("goes back and forward on Alt with an arrow, and on nothing near it", () => {
    const done = steps(false);
    const taken = [
      pressAt("ArrowLeft", { altKey: true }),
      pressAt("ArrowRight", { altKey: true }),
      pressAt("ArrowUp", { altKey: true }),
      pressAt("ArrowLeft", {}),
      pressAt("ArrowLeft", { altKey: true, ctrlKey: true }),
      pressAt("ArrowLeft", { altKey: true, shiftKey: true }),
      pressAt("ArrowLeft", { altKey: true, repeat: true }),
      pressAt("BracketLeft", { metaKey: true }),
    ];
    expect([done, taken]).toEqual([
      [-1, 1],
      [true, true, false, false, false, false, false, false],
    ]);
  });

  it("leaves Alt with an arrow to a terminal or a field with focus, and to an open modal", () => {
    const typing = steps(false, field);
    const inModal = steps(false, null, true);
    pressAt("ArrowLeft", { altKey: true });
    expect([typing, inModal]).toEqual([[], []]);
  });

  it("goes back and forward on Cmd with a bracket on a Mac, from a terminal too", () => {
    const done = steps(true, field);
    pressAt("BracketLeft", { metaKey: true });
    pressAt("BracketRight", { metaKey: true });
    pressAt("ArrowLeft", { altKey: true });
    pressAt("ArrowLeft", { metaKey: true });
    expect(done).toEqual([-1, 1]);
  });
});
