// @vitest-environment happy-dom
import { act, createElement } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, describe, expect, it, vi } from "vitest";
import { useRevealedLines } from "./reveal.ts";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const LINE = 50;
const BOX = 120;

afterEach(() => {
  vi.restoreAllMocks();
  document.body.replaceChildren();
});

const Box = ({ selected }: { selected: number }) =>
  createElement(
    "div",
    useRevealedLines(),
    [0, 1, 2, 3, 4, 5].map((at) =>
      createElement("button", {
        key: at,
        "data-line": at,
        "data-current": at === selected || undefined,
      }),
    ),
  );

function theBox(): HTMLElement {
  const found = document.querySelector<HTMLElement>("div > div");
  if (found === null) throw new Error("no box drawn");
  return found;
}

/** A box 120px high over six lines of 50px, laid out as a browser would while it scrolls. */
function lines() {
  vi.spyOn(Element.prototype, "getBoundingClientRect").mockImplementation(function (this: Element) {
    if (!this.hasAttribute("data-line")) return new DOMRect(0, 0, 100, BOX);
    const at = Number(this.getAttribute("data-line"));
    return new DOMRect(0, at * LINE - (this.parentElement?.scrollTop ?? 0), 100, LINE);
  });
  const root = createRoot(document.body.appendChild(document.createElement("div")));
  const select = (selected: number) => act(() => root.render(createElement(Box, { selected })));
  return { select, box: theBox };
}

describe("useRevealedLines", () => {
  it("shows the line that becomes selected whole, below the box or above it", () => {
    const { select, box } = lines();
    select(0);
    expect(box().scrollTop).toBe(0);
    select(4);
    expect(box().scrollTop).toBe(5 * LINE - BOX);
    select(1);
    expect(box().scrollTop).toBe(LINE);
  });

  it("moves nothing for a newly selected line that is already in view", () => {
    const { select, box } = lines();
    select(0);
    box().scrollTop = LINE;
    select(2);
    expect(box().scrollTop).toBe(LINE);
  });

  it("leaves a list the person scrolled where it is while the selection stays", () => {
    const { select, box } = lines();
    select(4);
    box().scrollTop = 0;
    select(4);
    expect(box().scrollTop).toBe(0);
  });
});
