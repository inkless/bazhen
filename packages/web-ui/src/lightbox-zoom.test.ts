import { describe, expect, it } from "vitest";
import { fitOf, pinched, scrollFor } from "./lightbox-zoom.ts";

const stage = { width: 800, height: 600 };

describe("a picture's size over the page", () => {
  it("fits the window whole by its longer side, and is never drawn over its own size", () => {
    const sizes = [
      [1600, 600],
      [800, 2400],
      [80, 60],
    ] as const;
    expect(sizes.map(([width, height]) => fitOf({ width, height }, stage))).toEqual([0.5, 0.25, 1]);
  });

  it("follows two fingers up to four times its own, and fits again at the least", () => {
    expect([0.2, 0.5, 0.7, 3, 9].map((scale) => pinched(scale, 0.5))).toEqual([
      null,
      null,
      0.7,
      3,
      4,
    ]);
  });

  it("is scrolled for the place pressed to stay under it, and no further than its start", () => {
    const at = { x: 400, y: 300 };
    const drawn = { width: 1600, height: 1200 };
    expect(scrollFor({ share: { x: 0.75, y: 0.5 }, at }, drawn)).toEqual({ left: 800, top: 300 });
    expect(scrollFor({ share: { x: 0.1, y: 0 }, at }, drawn)).toEqual({ left: 0, top: 0 });
  });
});
