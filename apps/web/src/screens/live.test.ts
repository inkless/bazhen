// @vitest-environment happy-dom
import { act, createElement } from "react";
import { type Root, createRoot } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { useClock, useShown } from "./live.ts";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const roots: Root[] = [];
beforeEach(() => vi.useFakeTimers({ now: 0 }));
afterEach(() => {
  for (const root of roots.splice(0)) act(() => root.unmount());
  vi.useRealTimers();
});

/** Draws a component that keeps what `use` gives on each draw, and draws it again with another. */
function draw<T>(first: () => T) {
  const seen: T[] = [];
  const root = createRoot(document.createElement("div"));
  roots.push(root);
  const Probe = ({ use }: { use: () => T }) => {
    seen.push(use());
    return null;
  };
  const show = (use: () => T) => act(() => root.render(createElement(Probe, { use })));
  show(first);
  return { seen, show };
}

describe("useClock", () => {
  it("moves on at its pace, and at a new pace once asked", () => {
    const { seen, show } = draw(() => useClock(1000));
    act(() => void vi.advanceTimersByTime(1500));
    show(() => useClock(100));
    act(() => void vi.advanceTimersByTime(100));
    expect([...new Set(seen)]).toEqual([0, 1000, 1600]);
  });

  it("moves on at the pace it is given for the time it stands at", () => {
    const { seen } = draw(() => useClock((now) => 1000 + now));
    act(() => void vi.advanceTimersByTime(1000));
    act(() => void vi.advanceTimersByTime(2000));
    act(() => void vi.advanceTimersByTime(3999));
    expect([...new Set(seen)]).toEqual([0, 1000, 3000]);
  });

  it("stays where it is pinned", () => {
    const { seen } = draw(() => useClock(1000, 7));
    act(() => void vi.advanceTimersByTime(5000));
    expect([...new Set(seen)]).toEqual([7]);
  });
});

describe("useShown", () => {
  it("keeps what the smaller view showed while a larger one loads", () => {
    const { seen, show } = draw(() => useShown<string>({ status: "loading" }));
    const before = seen.at(-1);
    show(() => useShown({ status: "ready", data: "a" }));
    show(() => useShown<string>({ status: "loading" }));
    expect([before, seen.at(-1)]).toEqual([undefined, "a"]);
  });

  it("shows nothing for a view that failed with nothing to show", () => {
    const { seen, show } = draw(() => useShown({ status: "ready", data: "a" }));
    show(() => useShown<string>({ status: "error" }));
    expect(seen.at(-1)).toBeUndefined();
  });
});
