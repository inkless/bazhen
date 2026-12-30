import { describe, expect, it } from "vitest";
import { labelsOn } from "./label-lines.ts";

/** Labels 20 high on lines of 24, each line given by where its labels end. */
const laidOut = (...lines: number[][]) =>
  lines.flatMap((ends, n) => ends.map((right) => ({ top: n * 24, height: 20, right })));

/** How many are shown on three lines of a box 300 wide, whose button needs 40. */
const shown = (...lines: number[][]) => labelsOn(laidOut(...lines), 3, 300, 40);

describe("labelsOn", () => {
  it("shows all that three lines hold, up to the end of the third", () => {
    expect([shown([100]), shown([100, 290], [280], [100, 300])]).toEqual([1, 5]);
  });

  it("shows those of the first three lines where there are more, less one where the button has no room", () => {
    const roomy = shown([290], [290], [100, 260], [100, 200]);
    const full = shown([290], [290], [100, 261], [100]);
    expect([roomy, full]).toEqual([4, 3]);
  });

  it("puts the button on the third line alone where one label fills it", () => {
    expect(shown([290], [290], [290], [290])).toBe(2);
  });

  it("takes labels a little apart in height for one line", () => {
    const uneven = [0, 3, 24, 48, 72].map((top) => ({ top, height: 20, right: 100 }));
    expect(labelsOn(uneven, 3, 300, 40)).toBe(4);
  });
});
