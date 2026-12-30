// @vitest-environment happy-dom
import { createElement } from "react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { mounted } from "../needs-you/needs.fixture.ts";
import { FoldedLabels } from "./LinkLabels.tsx";
import { stacked } from "./sizes.fixture.ts";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const { mount, unmount } = mounted();
afterEach(() => {
  unmount();
  vi.restoreAllMocks();
});

describe("FoldedLabels", () => {
  it("counts anew which labels fit when a script changed them", () => {
    stacked(".task-outside-label");
    const { element, render } = mount();
    const shown = (count: number) => {
      const labels = Array.from({ length: count }, (_, n) => ({
        text: `p${n}`,
        tone: "neutral" as const,
      }));
      render(createElement("div", null, createElement(FoldedLabels, { labels, name: "#1" })));
      return [
        element.querySelectorAll(".task-outside-label:not([hidden])").length,
        element.querySelector("button")?.textContent,
      ];
    };
    expect([2, 5, 10, 3].map(shown)).toEqual([
      [2, undefined],
      [3, "+2 more labels of #1"],
      [3, "+7 more labels of #1"],
      [3, undefined],
    ]);
  });
});
