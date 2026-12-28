// @vitest-environment happy-dom
import { afterEach, describe, expect, it, vi } from "vitest";
import { bringIntoSight, scrollerOf, topIn } from "./scroller.ts";

afterEach(() => {
  document.body.replaceChildren();
});

/** An element in a box in a pane that scrolls, which is 300 px high. */
function scrolling() {
  const pane = document.body.appendChild(document.createElement("div"));
  const box = pane.appendChild(document.createElement("div"));
  const element = box.appendChild(document.createElement("p"));
  pane.style.overflowY = "auto";
  Object.defineProperty(pane, "clientHeight", { value: 300 });
  return { pane, element };
}

describe("scrollerOf", () => {
  it("is the nearest that scrolls, however far up, and nothing where none does", () => {
    const { pane, element } = scrolling();
    expect(scrollerOf(element)).toBe(pane);
    expect(scrollerOf(pane)).toBeNull();
  });
});

describe("bringIntoSight", () => {
  it("leaves the pane where it is while the whole of the row is in sight", () => {
    const { pane } = scrolling();
    pane.scrollTop = 100;
    bringIntoSight(pane, 100, 30);
    bringIntoSight(pane, 370, 30);
    expect(pane.scrollTop).toBe(100);
  });

  it("puts a row that is above or below, or cut, in the middle", () => {
    const { pane } = scrolling();
    const scrolledFrom = (from: number, top: number) => {
      pane.scrollTop = from;
      bringIntoSight(pane, top, 30);
      return pane.scrollTop;
    };
    expect([scrolledFrom(1_000, 500), scrolledFrom(0, 500), scrolledFrom(100, 371)]).toEqual([
      365, 365, 236,
    ]);
  });
});

describe("topIn", () => {
  it("counts what is scrolled past, and where the pane itself stands", () => {
    const { pane, element } = scrolling();
    pane.scrollTop = 200;
    vi.spyOn(pane, "getBoundingClientRect").mockReturnValue(new DOMRect(0, 50));
    vi.spyOn(element, "getBoundingClientRect").mockReturnValue(new DOMRect(0, 80));
    expect(topIn(pane, element)).toBe(230);
  });
});
