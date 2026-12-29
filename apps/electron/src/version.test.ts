import { describe, expect, it } from "vitest";
import { isVersion, spoken } from "./version.ts";

describe("the version an app and a Bazhen speak", () => {
  it("is the lower of two that are one apart, and none beyond, where one is too old", () => {
    expect([3, 4, 5, 6, 7].map((bazhen) => spoken(5, bazhen))).toEqual(["bazhen", 4, 5, 5, "app"]);
  });

  it("is a whole number from 1 on", () => {
    const none = [0, -1, 1.5, "1", null, undefined, Number.NaN, Infinity, [1]];
    expect([1, 2, ...none].filter(isVersion)).toEqual([1, 2]);
  });
});
