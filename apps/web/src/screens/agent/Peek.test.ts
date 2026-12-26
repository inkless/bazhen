// @vitest-environment happy-dom
import { act, createElement } from "react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { sized } from "../tasks/sizes.fixture.ts";
import { Peek, useCuts } from "./Peek.tsx";
import { clear, draw } from "./page.fixture.ts";

afterEach(() => {
  clear();
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
});

/** Two texts in boxes of 40px, and whether either is cut; `grow` gives each another height. */
function two(first: number, second: number) {
  const heights = new Map([
    ["first", first],
    ["second", second],
  ]);
  const resized = sized(
    (of) => heights.get(of.textContent ?? "") ?? 0,
    () => 40,
  );
  const Both = () => {
    const { isCut, onCut } = useCuts();
    const peek = (name: string) => createElement(Peek, { key: name, lines: 2, name, onCut }, name);
    return createElement("div", { "data-any": isCut }, [...heights.keys()].map(peek));
  };
  const { box } = draw(Both, {});
  return {
    box,
    cut: () => [
      box.querySelector("[data-any]")?.getAttribute("data-any"),
      ...[...box.querySelectorAll(".agent-peek")].map((e) => e.matches("[data-cut]")),
    ],
    grow: (name: string, to: number) => {
      heights.set(name, to);
      resized();
    },
  };
}

describe("Peek", () => {
  it("tells of a text that doesn't fit, until none of them is cut", () => {
    const { cut, grow } = two(40, 41);
    const seen = [cut()];
    grow("first", 90);
    grow("second", 40);
    seen.push(cut());
    grow("first", 40);
    seen.push(cut());
    expect(seen).toEqual([
      ["true", false, true],
      ["true", true, false],
      ["false", false, false],
    ]);
  });

  it("is at its start again once focus leaves a link further down", () => {
    const { box } = two(90, 40);
    const peek = box.querySelector(".agent-peek");
    const at = (top: number) => Object.assign(Object(peek), { scrollTop: top });
    at(30);
    act(() => void peek?.dispatchEvent(new FocusEvent("focusout", { bubbles: true })));
    expect(peek?.scrollTop).toBe(0);
  });
});
