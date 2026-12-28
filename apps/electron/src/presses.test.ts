import { describe, expect, it } from "vitest";
import { presses } from "./presses.ts";

describe("what a person pressed in a page", () => {
  it("is good for one address, and there is none without it", () => {
    const hand = presses(() => 0);
    const before = hand.take();
    hand.pressed();
    hand.pressed();
    expect([before, hand.take(), hand.take()]).toEqual([false, true, false]);
  });

  it("counts for a second", () => {
    let now = 0;
    const hand = presses(() => now);
    hand.pressed();
    now = 999;
    const within = hand.take();
    hand.pressed();
    now += 1_000;
    expect([within, hand.take()]).toEqual([true, false]);
  });
});
