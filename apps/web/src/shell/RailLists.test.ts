// @vitest-environment happy-dom
import { act, createElement } from "react";
import { createPortal } from "react-dom";
import { type Root, createRoot } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { RailLists, useRailPointed } from "./RailLists.tsx";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const roots: Root[] = [];
beforeEach(() => vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] }));
afterEach(() => {
  for (const root of roots.splice(0)) act(() => root.unmount());
  document.body.replaceChildren();
  vi.useRealTimers();
  vi.restoreAllMocks();
});

/** What `selector` finds in `within`. */
function found(within: ParentNode, selector: string) {
  const element = within.querySelector(selector);
  if (element === null) throw new Error(`no ${selector}`);
  return element;
}

const Said = () => String(useRailPointed());

/** The box over a list that says whether it is pointed at. */
function draw() {
  const container = document.body.appendChild(document.createElement("div"));
  const root = createRoot(container);
  roots.push(root);
  /** Draws it, with a dialog opened from the lists, which is elsewhere on the page. */
  const show = (hasDialog: boolean) =>
    act(() => {
      const dialog = hasDialog && createPortal(createElement("dialog"), document.body);
      root.render(createElement(RailLists, null, createElement(Said), dialog));
    });
  show(false);
  type Moved = "pointerover" | "pointerout" | "pointermove" | "pointerdown";
  const move = (
    type: Moved,
    pointerType: string,
    on = found(container, ".bz-shell-fleet"),
    relatedTarget: Element = document.body,
  ) => {
    const init = { bubbles: true, pointerType, relatedTarget };
    act(() => void on.dispatchEvent(new PointerEvent(type, init)));
    return container.textContent;
  };
  /** The window is told focus has left it, which another window has unless `hasFocus`. */
  const blur = (hasFocus: boolean) => {
    vi.spyOn(document, "hasFocus").mockReturnValue(hasFocus);
    act(() => void window.dispatchEvent(new Event("blur")));
    return container.textContent;
  };
  return { container, move, show, blur };
}

describe("RailLists", () => {
  it("tells its lists when a mouse comes over them, and as soon as it leaves", () => {
    const { container, move } = draw();
    const before = container.textContent;
    expect([before, move("pointerover", "mouse"), move("pointerout", "mouse")]).toEqual([
      "false",
      "true",
      "false",
    ]);
  });

  it("is still pointed at when a finger lifts, until its click has had time to come", () => {
    const { container, move } = draw();
    move("pointerover", "touch");
    move("pointerout", "touch");
    act(() => void vi.advanceTimersByTime(299));
    const before = container.textContent;
    act(() => void vi.advanceTimersByTime(1));
    expect([before, container.textContent]).toEqual(["true", "false"]);
  });

  it("isn't pointed at from a dialog opened from its lists, nor once that closes under a mouse", () => {
    const { container, move, show } = draw();
    const lists = found(container, ".bz-shell-fleet");
    move("pointerover", "mouse");
    show(true);
    const dialog = found(document, "dialog");
    const seen = [move("pointerout", "mouse", lists, lists)];
    seen.push(move("pointerout", "mouse", lists, dialog));
    seen.push(move("pointerover", "mouse", dialog), move("pointermove", "mouse", dialog));
    // As browsers do, what the mouse is over next is told, and not that it left the dialog.
    show(false);
    seen.push(move("pointerover", "mouse", document.body));
    expect(seen).toEqual(["true", "false", "false", "false", "false"]);
  });

  it("isn't pointed at by a mouse at rest once another window has focus, until that moves", () => {
    const { move, blur } = draw();
    const seen = [move("pointerover", "mouse"), blur(false)];
    // A browser says this too of a mouse at rest that lines have moved under.
    seen.push(move("pointerover", "mouse"), move("pointermove", "mouse"));
    expect(seen).toEqual(["true", "false", "false", "true"]);
  });

  it("is still pointed at as focus goes into a frame of the page, and not once it goes further", () => {
    const { move, blur } = draw();
    move("pointerover", "mouse");
    expect([blur(true), blur(false)]).toEqual(["true", "false"]);
  });
});
