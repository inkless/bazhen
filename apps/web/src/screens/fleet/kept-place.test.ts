// @vitest-environment happy-dom
import { act, createElement, useRef } from "react";
import { type Root, createRoot } from "react-dom/client";
import { afterEach, describe, expect, it, vi } from "vitest";
import { LINE, layOut } from "./kept-place.fixture.ts";
import { useKeptPlace } from "./kept-place.ts";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const roots: Root[] = [];
afterEach(() => {
  for (const root of roots.splice(0)) act(() => root.unmount());
  document.body.replaceChildren();
  vi.restoreAllMocks();
});

function useKeptList() {
  const list = useRef<HTMLElement>(null);
  return { list, keep: useKeptPlace(list) };
}

/** A line for each letter of `ids`, and a button that keeps their place at the next draw. */
function List({ ids }: { ids: string }) {
  const { list, keep } = useKeptList();
  const lines = ids.split("").map((id) => createElement("p", { key: id, "data-agent": id }));
  return createElement("section", { ref: list }, createElement("button", { onClick: keep }), lines);
}

/** A box of `ids`' lines, scrolled by `scrolled`, which `show` draws again and `keep` keeps the place of. */
function draw(ids: string, scrolled: number) {
  const box = document.body.appendChild(document.createElement("div"));
  const root = createRoot(box);
  roots.push(root);
  const show = (now: string) => {
    act(() => root.render(createElement(List, { ids: now })));
    return box.scrollTop;
  };
  show(ids);
  layOut(box);
  box.scrollTop = scrolled;
  return { show, keep: () => box.querySelector("button")?.click() };
}

describe("useKeptPlace", () => {
  it.each([
    ["those above go", "defghijk", 1 * LINE],
    ["one comes in above", "xabcdefghijk", 5 * LINE],
    ["one in sight goes to the top", "fabcdeghijk", 4 * LINE],
    ["all of them go", "abc", 4 * LINE],
  ])("scrolls as far as the lines in sight have moved as %s", (_, after, scrolled) => {
    const { show, keep } = draw("abcdefghijk", 4 * LINE);
    keep();
    expect(show(after)).toBe(scrolled);
  });

  it("leaves a list at its top there as a line comes in", () => {
    const { show, keep } = draw("abcdefghijk", 0);
    keep();
    expect(show("xabcdefghijk")).toBe(0);
  });

  it("scrolls for the one draw it was told of, and for none after it", () => {
    const { show, keep } = draw("abcdefghijk", 4 * LINE);
    keep();
    expect([show("bcdefghijk"), show("cdefghijk")]).toEqual([3 * LINE, 3 * LINE]);
  });
});
