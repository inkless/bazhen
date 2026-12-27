// @vitest-environment happy-dom
import { act, createElement } from "react";
import { type Root, createRoot } from "react-dom/client";
import { createPortal } from "react-dom";
import { afterEach, describe, expect, it } from "vitest";
import { ARROWS, rowAfter, stepRows } from "./row-keys.ts";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const roots: Root[] = [];
afterEach(() => {
  for (const root of roots.splice(0)) act(() => root.unmount());
  document.body.replaceChildren();
});

const row = (id: string) =>
  createElement(
    "div",
    { key: id, id, className: "row", tabIndex: -1 },
    createElement("button", { id: `${id}-button` }),
    createElement("textarea", { id: `${id}-field` }),
  );

/**
 * A screen of two rows, each with a button and a field, and an overlay drawn outside it; under a
 * search box where it has one.
 */
function screen(hasBox = false) {
  const root = createRoot(document.body.appendChild(document.createElement("div")));
  roots.push(root);
  const overlay = createPortal(createElement("button", { id: "overlay" }), document.body);
  act(() =>
    root.render(
      createElement(
        "section",
        { id: "pane", tabIndex: 0, onKeyDown: (event) => stepRows(event, ".row") },
        hasBox && createElement("input", { id: "box", type: "search" }),
        row("a"),
        row("b"),
        overlay,
      ),
    ),
  );
}

/** Where focus goes when `key` is pressed on the element `from`, and whether the page took it. */
function press(from: string, key: string, held: KeyboardEventInit = {}) {
  document.getElementById(from)?.focus();
  const event = new KeyboardEvent("keydown", { key, bubbles: true, cancelable: true, ...held });
  act(() => void document.activeElement?.dispatchEvent(event));
  return [document.activeElement?.id, event.defaultPrevented];
}

describe("rowAfter", () => {
  it("starts at the first row going down and the last going up, and steps nowhere in no rows", () => {
    expect([
      rowAfter(ARROWS, "ArrowDown", -1, 3),
      rowAfter(ARROWS, "ArrowUp", -1, 3),
      rowAfter(ARROWS, "ArrowDown", -1, 0),
    ]).toEqual([0, 2, undefined]);
  });
});

describe("stepRows", () => {
  it("moves to a row from the screen around them, and on from a control in one", () => {
    screen();
    expect([press("pane", "j"), press("pane", "ArrowUp"), press("a-button", "ArrowDown")]).toEqual([
      ["a", true],
      ["b", true],
      ["b", true],
    ]);
  });

  it("leads by the arrows alone from the search box to the first row, and back", () => {
    screen(true);
    expect([
      press("box", "ArrowDown"),
      press("a-button", "ArrowUp"),
      press("b", "ArrowUp"),
      press("a", "k"),
      press("box", "j"),
      press("box", "ArrowUp"),
    ]).toEqual([
      ["a", true],
      ["box", true],
      ["a", true],
      ["b", true],
      ["box", false],
      ["box", false],
    ]);
  });

  it("leaves a key typed in a field, held with a modifier or pressed in an overlay", () => {
    screen();
    expect([
      press("a-field", "j"),
      press("a", "j", { ctrlKey: true }),
      press("overlay", "j"),
      press("a", "x"),
    ]).toEqual([
      ["a-field", false],
      ["a", false],
      ["overlay", false],
      ["a", false],
    ]);
  });
});
