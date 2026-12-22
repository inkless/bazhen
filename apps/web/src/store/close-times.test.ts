import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { createCloseTimes } from "./close-times.ts";

beforeEach(() => {
  vi.useFakeTimers();
});
afterEach(() => {
  vi.useRealTimers();
});

describe("createCloseTimes", () => {
  it("keeps when each close was sent until it is forgotten, telling its watchers", () => {
    const times = createCloseTimes();
    const wake = vi.fn<() => void>();
    const stop = times.watch(wake);
    times.keep("a", 5, 100);
    times.keep("b", 6, 100);
    times.forget("a");
    stop();
    times.keep("c", 7, 100);
    expect([[...times.current()], wake.mock.calls.length]).toEqual([
      [
        ["b", 6],
        ["c", 7],
      ],
      3,
    ]);
  });

  it("forgets each close once its time is up, counted from the last one sent", () => {
    const times = createCloseTimes();
    times.keep("a", 5, 100);
    times.keep("b", 6, 100);
    vi.advanceTimersByTime(60);
    times.keep("b", 7, 100);
    vi.advanceTimersByTime(60);
    const after = [...times.current()];
    vi.advanceTimersByTime(60);
    expect([after, [...times.current()]]).toEqual([[["b", 7]], []]);
  });
});
