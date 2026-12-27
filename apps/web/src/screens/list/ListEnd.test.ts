// @vitest-environment happy-dom
import { act, createElement } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { Paged } from "../../subjects/paged.ts";
import { fakeSight } from "./list-end.fixture.ts";
import { ListEnd } from "./ListEnd.tsx";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

let sight: ReturnType<typeof fakeSight>;
beforeEach(() => {
  sight = fakeSight();
});
afterEach(() => {
  document.body.replaceChildren();
  vi.unstubAllGlobals();
});

const LIST: Paged<number> = { rows: [1], count: 3, next: "1", more: "idle" };

function end() {
  const element = document.createElement("div");
  document.body.append(element);
  const root = createRoot(element);
  let asked = 0;
  const onMore = () => {
    asked += 1;
  };
  const draw = (over: Partial<Paged<number>>) =>
    act(() =>
      root.render(createElement(ListEnd, { list: { ...LIST, ...over }, rest: "the rest", onMore })),
    );
  return { element, draw, asked: () => asked };
}

describe("ListEnd", () => {
  it("asks for the next page as it comes near, not while one is read, and again after it", async () => {
    const { draw, asked } = end();
    draw({});
    await sight.reachEnds(false);
    const seen = [asked()];
    await sight.reachEnds();
    seen.push(asked());
    draw({ more: "reading" });
    await sight.reachEnds();
    seen.push(asked());
    draw({ rows: [1, 2], next: "2" });
    await sight.reachEnds();
    seen.push(asked());
    draw({ rows: [1, 2, 3], next: null });
    await sight.reachEnds();
    expect([...seen, asked()]).toEqual([0, 1, 1, 2, 2]);
  });

  it("says why the rest can't be read, and tries again only once pressed", async () => {
    const { element, draw, asked } = end();
    draw({ more: { why: "couldn't reach the daemon" } });
    await sight.reachEnds();
    const before = [element.querySelector("[role=alert]")?.textContent, asked()];
    act(() => element.querySelector("button")?.click());
    expect([before, asked()]).toEqual([
      ["Couldn't read the rest: couldn't reach the daemon Retry", 0],
      1,
    ]);
  });
});
