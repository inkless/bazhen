// @vitest-environment happy-dom
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { KEPT_FOR_MS, type TypedEarly, giveTyped, keepTyped, takeTyped } from "./typed-early.ts";

beforeEach(() => void vi.useFakeTimers());
afterEach(() => void vi.useRealTimers());

/** What is kept of `texts`, each typed `apart` ms after the one before, a moment after the last. */
function keptOf(texts: readonly string[], apart: number) {
  const typed = keepTyped(window);
  for (const text of texts) {
    typed.keep({ text });
    vi.advanceTimersByTime(apart);
  }
  const { all, isUntold } = typed.end();
  return [all.map(({ text }) => text).join(""), isUntold];
}

it("keeps what is typed in order", () => {
  expect(keptOf(["l", "s", "\r"], 100)).toEqual(["ls\r", false]);
});

it("drops all of it once the first has waited too long, what comes after too, and says so", () => {
  expect(keptOf(["rm ", "-r ", "build", "\r"], KEPT_FOR_MS / 2)).toEqual(["", true]);
});

it("keeps nothing after a drop, nor after it was handed over", () => {
  const dropped = keepTyped(window);
  dropped.keep({ text: "a" });
  dropped.drop();
  dropped.keep({ text: "b" });
  const handed = keepTyped(window);
  handed.end();
  handed.keep({ text: "c" });
  expect([dropped.end(), handed.end(), vi.getTimerCount()]).toEqual([
    { all: [], isUntold: false },
    { all: [], isUntold: false },
    0,
  ]);
});

it("gives what was typed to the terminal of its input alone, and drops it where there is none", () => {
  const [input, bare] = [document.createElement("textarea"), document.createElement("textarea")];
  const taken: TypedEarly[] = [];
  takeTyped(input, (typed) => void taken.push(typed));
  const [first, second] = [keepTyped(window), keepTyped(window)];
  second.keep({ text: "a" });
  giveTyped(input, first);
  giveTyped(bare, second);
  expect([taken, second.isEmpty()]).toEqual([[first], true]);
});
