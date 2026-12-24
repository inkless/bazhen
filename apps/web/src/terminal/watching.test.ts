import { describe, expect, it } from "vitest";
import {
  isUnderTopWords,
  panned,
  TOP_WORDS_PX,
  WATCHED_FONT_FLOOR_PX,
  watchedFont,
} from "./watching.ts";

/** Cells rounded to whole pixels, as on a screen with one device pixel to each. */
const WIDTHS: Record<number, number> = { 13: 8, 12: 8, 11: 7, 10: 6 };
const cellAt = (size: number) => ({ width: WIDTHS[size] ?? NaN, height: 17 });

describe("the font a watched grid is drawn in", () => {
  it("is the view's own when the columns fit, however much room is left", () => {
    expect(watchedFont(100, 800, 13, cellAt)).toBe(13);
    expect(watchedFont(40, 800, 13, cellAt)).toBe(13);
  });

  it("shrinks to the largest whole size whose columns fit, as its cells are drawn", () => {
    // In step with the font, a cell at 12px would be 7.4px wide, and fit.
    expect(watchedFont(100, 750, 13, cellAt)).toBe(11);
    expect(watchedFont(100, 699, 13, cellAt)).toBe(10);
  });

  it("stops shrinking at the floor", () => {
    expect(watchedFont(400, 300, 13, cellAt)).toBe(WATCHED_FONT_FLOOR_PX);
  });
});

describe("panning to the cursor", () => {
  it("stays where it is while the cursor shows", () => {
    expect(panned({ at: 100, shows: 200 }, 100, 108)).toBe(100);
    expect(panned({ at: 100, shows: 200 }, 292, 300)).toBe(100);
  });

  it("moves just far enough to show a cursor past either edge", () => {
    expect(panned({ at: 100, shows: 200 }, 92, 100)).toBe(92);
    expect(panned({ at: 100, shows: 200 }, 296, 304)).toBe(104);
  });

  it("shows the start of a cell larger than the box", () => {
    expect(panned({ at: 0, shows: 5 }, 40, 48)).toBe(40);
  });
});

describe("the words floated over a watched terminal", () => {
  it("leave the top while the cursor's line is under them", () => {
    expect([0, TOP_WORDS_PX - 1, TOP_WORDS_PX].map((y) => isUnderTopWords(y, 260, false))).toEqual([
      true,
      true,
      false,
    ]);
  });

  it("come back only once the line is in the lower half", () => {
    expect([TOP_WORDS_PX, 129, 130].map((y) => isUnderTopWords(y, 260, true))).toEqual([
      true,
      true,
      false,
    ]);
  });
});
