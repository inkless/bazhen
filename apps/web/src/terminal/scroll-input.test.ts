import { describe, expect, it } from "vitest";
import { GLIDE_REPORTS, GLIDE_STEPS_PER_FRAME, glideMoves, glideSteps } from "./scroll-input.ts";

describe("a glide's rows at once", () => {
  it("holds a program fed arrow keys or mouse reports to a few, either way", () => {
    expect([glideSteps(40, "arrows"), glideSteps(-40, "app"), glideSteps(2, "arrows")]).toEqual([
      GLIDE_STEPS_PER_FRAME,
      -GLIDE_REPORTS.most,
      2,
    ]);
  });

  it("moves the page's own scrollback by all of them", () => {
    expect(glideSteps(40, "local")).toBe(40);
  });
});

describe("whether a glide moves in a frame", () => {
  it("leaves a program's wheel reports a pause between bursts, and moves the rest each frame", () => {
    const { every } = GLIDE_REPORTS;
    expect([glideMoves(every - 1, "app"), glideMoves(every, "app")]).toEqual([false, true]);
    expect([glideMoves(0, "local"), glideMoves(0, "arrows")]).toEqual([true, true]);
  });
});
