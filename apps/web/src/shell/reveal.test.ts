// @vitest-environment happy-dom
import { act, createElement } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, describe, expect, it, vi } from "vitest";
import { useRevealedLines } from "./reveal.ts";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const LINE = 50;
const BOX = 120;
/** The height of a heading that stays over its lines. */
const HEAD = 20;

afterEach(() => {
  vi.restoreAllMocks();
  document.body.replaceChildren();
});

function Box({ selected, isHeaded }: { selected: number; isHeaded: boolean }) {
  const buttons = [0, 1, 2, 3, 4, 5].map((at) =>
    createElement("button", {
      key: at,
      "data-line": at,
      "data-current": at === selected || undefined,
    }),
  );
  const group = createElement(
    "section",
    { className: "fleet-group" },
    createElement("header"),
    buttons,
  );
  return createElement("div", useRevealedLines(), isHeaded ? group : buttons);
}

function theBox(): HTMLElement {
  const found = document.querySelector<HTMLElement>("div > div");
  if (found === null) throw new Error("no box drawn");
  return found;
}

/**
 * A box 120px high over six lines of 50px, laid out as a browser would while it scrolls; where
 * `isHeaded`, a heading of 20px stays over them at its top.
 */
function lines(isHeaded = false) {
  vi.spyOn(HTMLElement.prototype, "clientHeight", "get").mockReturnValue(HEAD);
  vi.spyOn(Element.prototype, "getBoundingClientRect").mockImplementation(function (this: Element) {
    if (!this.hasAttribute("data-line")) return new DOMRect(0, 0, 100, BOX);
    const at = Number(this.getAttribute("data-line"));
    return new DOMRect(0, at * LINE - (this.closest("div")?.scrollTop ?? 0), 100, LINE);
  });
  const root = createRoot(document.body.appendChild(document.createElement("div")));
  const select = (selected: number) =>
    act(() => root.render(createElement(Box, { selected, isHeaded })));
  return { select, box: theBox, root };
}

/** A list of agents in two sections, the open one, six lines down, in the first or the second. */
const Sections = ({ list, isFirst }: { list: string; isFirst: boolean }) => {
  const open = createElement("button", { "data-agent": "a", "data-current": true, "data-line": 5 });
  const sections = [isFirst, !isFirst].map((isHere, at) =>
    createElement("ul", { key: at }, isHere && open),
  );
  const drawn = createElement("section", { key: list, className: "fleet-list" }, sections);
  return createElement("div", useRevealedLines(), drawn);
};

describe("useRevealedLines", () => {
  it("leaves the list where it is as the open agent changes section, and shows it in another list", () => {
    const { box, root } = lines();
    const show = (list: string, isFirst: boolean) =>
      act(() => root.render(createElement(Sections, { list, isFirst })));
    show("all", true);
    const seen = [box().scrollTop];
    box().scrollTop = 0;
    show("all", false);
    seen.push(box().scrollTop);
    show("lark", false);
    expect([...seen, box().scrollTop]).toEqual([6 * LINE - BOX, 0, 6 * LINE - BOX]);
  });

  it("shows the line that becomes selected whole, below the box or above it", () => {
    const { select, box } = lines();
    select(0);
    expect(box().scrollTop).toBe(0);
    select(4);
    expect(box().scrollTop).toBe(5 * LINE - BOX);
    select(1);
    expect(box().scrollTop).toBe(LINE);
  });

  it("shows a line above the box clear of the heading that stays over it", () => {
    const { select, box } = lines(true);
    select(4);
    select(1);
    expect(box().scrollTop).toBe(LINE - HEAD);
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
