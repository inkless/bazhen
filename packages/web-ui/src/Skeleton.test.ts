import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";
import { Skeleton } from "./Skeleton.tsx";

const draw = (props: Parameters<typeof Skeleton>[0]) =>
  renderToStaticMarkup(createElement(Skeleton, props));

describe("Skeleton", () => {
  it("draws nothing until its delay has passed, so a quick load doesn't flicker", () => {
    expect(draw({ label: "Loading" })).toBe("");
  });

  it("reads out what is loading, and hides its bars from a reader", () => {
    const markup = draw({ label: "Loading what needs you", rows: 2, delay: 0 });
    expect([
      markup.match(/role="status"/g)?.length,
      markup.match(/class="skeleton-row" aria-hidden="true"/g)?.length,
      markup.includes('<span class="visually-hidden">Loading what needs you</span>'),
      markup.includes("aria-busy"),
    ]).toEqual([1, 2, true, false]);
  });
});
