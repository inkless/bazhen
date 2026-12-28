// @vitest-environment happy-dom
import { act, createElement } from "react";
import { type Root, createRoot } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { QUIET_FOR_MS, useQuietReturn } from "./quiet-return.ts";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const roots: Root[] = [];
beforeEach(() => vi.useFakeTimers());
afterEach(() => {
  for (const root of roots.splice(0)) act(() => root.unmount());
  Reflect.deleteProperty(document, "visibilityState");
  vi.useRealTimers();
});

/** Shows or hides the page, as the browser tells it. */
function turn(visibilityState: "visible" | "hidden") {
  Object.defineProperty(document, "visibilityState", {
    configurable: true,
    value: visibilityState,
  });
  act(() => void document.dispatchEvent(new Event("visibilitychange")));
}
const pass = (ms: number) => act(() => void vi.advanceTimersByTime(ms));

/** What a page says of a connection that is away or not, and each thing it has said. */
function page() {
  const said: string[] = [];
  const root = createRoot(document.createElement("div"));
  roots.push(root);
  const Page = ({ isAway }: { isAway: boolean }) => {
    const isQuiet = useQuietReturn(isAway);
    const words = isAway && !isQuiet ? "away" : "";
    if (said.at(-1) !== words) said.push(words);
    return null;
  };
  const show = (isAway: boolean) => act(() => root.render(createElement(Page, { isAway })));
  show(false);
  return { said, show };
}

describe("a page that is shown again", () => {
  it("says nothing of a connection that is back soon after, whenever it was lost", () => {
    const { said, show } = page();
    turn("hidden");
    show(true);
    turn("visible");
    pass(QUIET_FOR_MS - 1);
    show(false);
    turn("hidden");
    turn("visible");
    show(true);
    pass(QUIET_FOR_MS - 1);
    show(false);
    expect(said).toEqual([""]);
  });

  it("says a connection is away once it isn't back in time", () => {
    const { said, show } = page();
    turn("hidden");
    turn("visible");
    show(true);
    pass(QUIET_FOR_MS - 1);
    const early = [...said];
    pass(1);
    expect([early, said]).toEqual([[""], ["", "away"]]);
  });

  it("goes on saying what it said before it was hidden", () => {
    const { said, show } = page();
    show(true);
    turn("hidden");
    turn("visible");
    expect(said).toEqual(["", "away"]);
  });
});
