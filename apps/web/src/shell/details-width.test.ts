import { describe, expect, it } from "vitest";
import { parseWidth, widestDetails } from "./details-width.tsx";

describe("widestDetails", () => {
  it("leaves the terminal its columns at the size of its text, and the rail its room", () => {
    const widths = [
      { isRailShown: true, fontSize: 14 },
      { isRailShown: true, fontSize: 20 },
      { isRailShown: false, fontSize: 14 },
    ].map((beside) => widestDetails(1600, beside));
    expect(widths).toEqual([740, 524, 1080]);
  });

  it("is never less than Details are until resized", () => {
    expect(widestDetails(1200, { isRailShown: true, fontSize: 20 })).toBe(372);
  });
});

describe("parseWidth", () => {
  it("takes a whole number of px that isn't under the least, and nothing else", () => {
    const stored = [null, "", "wide", "319", "400.5", "320", "900"];
    expect(stored.map(parseWidth)).toEqual([null, null, null, null, null, 320, 900]);
  });
});
