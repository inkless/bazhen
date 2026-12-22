// @vitest-environment happy-dom
import { afterEach, describe, expect, it } from "vitest";
import type { Focused } from "./match.ts";
import { listenForPageKeys } from "./page-keys.ts";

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
  const waits: boolean[] = [];
  const state = { modal: false, focused: null as Focused | null, terminal: true };
  const stop = listenForPageKeys(
    {
      window,
      activeElement: () => state.focused,
      modalOpen: () => state.modal,
    },
    {
      go: (action) => done.push(action),
      back: () => {
        if (state.terminal) done.push("terminal");
        return state.terminal;
      },
      waits: (waiting) => waits.push(waiting),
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
  return { widget, waits, done, state, press };
}

describe("listenForPageKeys", () => {
  it("goes to Needs you on G then N, and to Tasks on G then T", () => {
    const { done, press } = open();
    const taken = ["g", "n", "g", "t"].map((key) => press(key));
    expect([done, taken]).toEqual([
      ["needs-you", "tasks"],
      [false, true, false, true],
    ]);
  });

  it("says G waits until the next key, whatever it is", () => {
    const { waits, press } = open();
    const said = ["g", "n", "g", "x", "g", "Escape"].map((key) => {
      press(key);
      return waits.at(-1);
    });
    expect([said, waits.length]).toEqual([[true, false, true, false, true, false], 6]);
  });

  it("only ends G's wait on any other key, a second G and Escape among them", () => {
    const { widget, done, press } = open();
    for (const key of ["g", "g", "t", "g", "Escape", "n"]) press(key);
    press("g");
    widget.addEventListener("keydown", (event) => event.stopPropagation(), { once: true });
    press("j");
    press("n");
    for (const key of ["g", "t"]) press(key);
    expect(done).toEqual(["tasks"]);
  });

  it("takes G, N and T with Caps Lock on, and not with Shift", () => {
    const { done, press } = open();
    for (const key of ["G", "N", "G", "T"]) press(key);
    press("G", { shiftKey: true });
    press("n");
    expect(done).toEqual(["needs-you", "tasks"]);
  });

  it("keeps G's wait through its own repeats", () => {
    const { done, press } = open();
    press("g");
    press("g", { repeat: true });
    press("n");
    expect(done).toEqual(["needs-you"]);
  });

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
    press("g");
    press("n");
    state.focused = null;
    press("Escape", { shiftKey: true });
    press("Escape", { repeat: true });
    press("Escape", { isComposing: true });
    press("g", { ctrlKey: true });
    press("n");
    press("Escape");
    expect(done).toEqual(["terminal"]);
  });

  it("leaves every key to an open modal, even one that does nothing with it", () => {
    const { done, state, press } = open();
    state.modal = true;
    const taken = ["Escape", "g", "n"].map((key) => press(key));
    state.modal = false;
    press("Escape");
    expect([done, taken]).toEqual([["terminal"], [false, false, false]]);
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
