// @vitest-environment happy-dom
import { act, createElement } from "react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { mounted } from "../needs-you/needs.fixture.ts";
import { Fold } from "./Fold.tsx";
import { button, press } from "./forms.fixture.ts";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const { mount, unmount } = mounted();
afterEach(() => {
  unmount();
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
});

const ALL = "Show all of it";

/** A text `height` tall in a fold of 372px, in a pane; `grow` changes that and says so. */
function folded(height: number) {
  const text = { height };
  const watching = new Set<() => void>();
  vi.stubGlobal(
    "ResizeObserver",
    class {
      readonly #seen: () => void;
      constructor(seen: () => void) {
        this.#seen = seen;
      }
      observe() {
        watching.add(this.#seen);
      }
      disconnect() {
        watching.delete(this.#seen);
      }
    },
  );
  vi.spyOn(Element.prototype, "scrollHeight", "get").mockImplementation(() => text.height);
  vi.spyOn(HTMLElement.prototype, "clientHeight", "get").mockImplementation(() =>
    Math.min(text.height, 372),
  );
  const { element, render } = mount();
  const draw = () =>
    render(
      createElement("div", { className: "bz-scroll-pane" }, createElement(Fold, null, "Text")),
    );
  draw();
  const box = element.querySelector<HTMLElement>(".task-fold");
  const pane = element.querySelector(".bz-scroll-pane");
  if (box === null || pane === null) throw new Error("nothing is drawn");
  return {
    box,
    pane,
    draw,
    isFolded: () => [box.matches("[data-folded]"), button(ALL) !== undefined],
    grow: (to: number) => {
      text.height = to;
      act(() => {
        for (const seen of watching) seen();
      });
    },
    /** Goes to what is `by` into the text, as a find in the page does. */
    reach: (by: number) =>
      act(() => {
        box.scrollTop = by;
        box.dispatchEvent(new Event("scroll"));
      }),
  };
}

describe("Fold", () => {
  it("folds a text only where it doesn't fit, and once it no longer does", () => {
    const { isFolded, grow } = folded(372);
    expect(isFolded()).toEqual([false, false]);
    grow(373);
    expect(isFolded()).toEqual([true, true]);
    grow(300);
    expect(isFolded()).toEqual([false, false]);
  });

  it("shows all of it when asked, and has the focus its button had", async () => {
    const { box, isFolded } = folded(900);
    await press(ALL);
    expect([isFolded(), box.matches("[data-open]")]).toEqual([[false, false], true]);
    expect(document.activeElement).toBe(box);
  });

  it("opens as the browser goes to what is hidden, which stays where it is seen", () => {
    const { box, pane, isFolded, reach, draw } = folded(900);
    pane.scrollTop = 100;
    reach(0);
    expect(isFolded()).toEqual([true, true]);
    reach(240);
    expect([isFolded(), pane.scrollTop]).toEqual([[false, false], 340]);
    expect(document.activeElement).not.toBe(box);
    draw();
    expect(pane.scrollTop).toBe(340);
  });
});
