// @vitest-environment happy-dom
import { act, createElement } from "react";
import { type Root, createRoot } from "react-dom/client";
import { afterEach, describe, expect, it, vi } from "vitest";
import { usePanels } from "../../subjects/panels.ts";
import { fakeSubjects } from "../../subjects/subjects.fixture.ts";
import { DockEdge } from "./DockEdge.tsx";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const roots: Root[] = [];
afterEach(() => {
  for (const root of roots.splice(0)) act(() => root.unmount());
  document.body.replaceChildren();
  vi.unstubAllGlobals();
});

/** The edge in a room of `height`, whose terminal keeps 200px of it and whose dock has 150 or more. */
function drawn(height: number) {
  const wakes = new Set<() => void>();
  vi.stubGlobal(
    "ResizeObserver",
    class {
      readonly #wake: () => void;
      constructor(wake: () => void) {
        this.#wake = wake;
      }
      observe() {
        wakes.add(this.#wake);
      }
      disconnect() {
        wakes.delete(this.#wake);
      }
    },
  );
  const room = document.body.appendChild(document.createElement("div"));
  room.style.setProperty("--agent-least", "200px");
  room.style.setProperty("--dock-least", "150px");
  let now = height;
  Object.defineProperty(room, "clientHeight", { get: () => now });
  const { Provide } = fakeSubjects();
  let panels: ReturnType<typeof usePanels> | undefined;
  const Panels = () => {
    panels = usePanels();
    return null;
  };
  const root = createRoot(room.appendChild(document.createElement("div")));
  roots.push(root);
  const ref = { current: room };
  act(() =>
    root.render(
      createElement(Provide, null, createElement(DockEdge, { room: ref }), createElement(Panels)),
    ),
  );
  const edge = room.querySelector("[role=separator]");
  return {
    edge,
    give: (px: number | null) => act(() => panels?.size("shells", px)),
    grow: (px: number) =>
      act(() => {
        now = px;
        for (const wake of wakes) wake();
      }),
    heights: () =>
      ["aria-valuemin", "aria-valuenow", "aria-valuemax"].map((name) =>
        Number(edge?.getAttribute(name)),
      ),
  };
}

describe("DockEdge", () => {
  it("has the dock at its usual part of the room until it is given a height, within what both terminals keep", () => {
    const { heights, give } = drawn(1000);
    const seen = [heights()];
    for (const px of [500, 900, null]) {
      give(px);
      seen.push(heights());
    }
    expect(seen).toEqual([
      [150, 380, 800],
      [150, 500, 800],
      [150, 800, 800],
      [150, 380, 800],
    ]);
  });

  it("follows the room's height, and never leaves the dock less than its own least", () => {
    const { heights, give, grow } = drawn(1000);
    give(500);
    const seen = [];
    for (const px of [600, 300, 1000]) {
      grow(px);
      seen.push(heights());
    }
    expect(seen).toEqual([
      [150, 400, 400],
      [150, 150, 150],
      [150, 500, 800],
    ]);
  });
});
