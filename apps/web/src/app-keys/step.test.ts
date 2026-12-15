import { describe, expect, it } from "vitest";
import { stepThrough } from "./step.ts";

const IDS = ["a", "b", "c"];

describe("stepThrough", () => {
  it("steps to the next and the previous, round from either end", () => {
    expect([
      stepThrough(IDS, "a", 1),
      stepThrough(IDS, "c", 1),
      stepThrough(IDS, "b", -1),
      stepThrough(IDS, "a", -1),
    ]).toEqual(["b", "a", "a", "c"]);
  });

  it("starts at the first going on and the last going back, from none or one gone", () => {
    expect([
      stepThrough(IDS, null, 1),
      stepThrough(IDS, null, -1),
      stepThrough(IDS, "gone", 1),
      stepThrough(IDS, "gone", -1),
      stepThrough([], null, 1),
    ]).toEqual(["a", "c", "a", "c", undefined]);
  });
});
