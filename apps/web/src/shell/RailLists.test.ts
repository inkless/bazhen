// @vitest-environment happy-dom
import { act, createElement } from "react";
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
});

const Said = () => String(useRailPointed());

/** The box over a list that says whether it is pointed at. */
function draw() {
  const container = document.body.appendChild(document.createElement("div"));
  const root = createRoot(container);
  roots.push(root);
  act(() => root.render(createElement(RailLists, null, createElement(Said))));
  const move = (type: "pointerover" | "pointerout", pointerType: string) => {
    const init = { bubbles: true, pointerType, relatedTarget: document.body };
    act(() => void container.firstElementChild?.dispatchEvent(new PointerEvent(type, init)));
    return container.textContent;
  };
  return { container, move };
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
});
