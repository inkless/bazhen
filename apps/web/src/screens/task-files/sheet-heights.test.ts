import { describe, expect, it } from "vitest";
import { type Height, afterHandle, isSheets, restsAt, stopsIn } from "./sheet-heights.ts";

const STOPS = stopsIn(700, 250);

describe("the heights of the answers' sheet", () => {
  it("shows a bar, then as much as the decision at hand needs, then nearly all of the page", () => {
    expect(STOPS).toEqual({ block: 690, down: { low: 624, half: 374, full: 0 } });
  });

  it("leaves some of the page in sight above a long decision", () => {
    expect(stopsIn(700, 900).down.half).toBe(690 - 434);
  });

  it("never stands higher than its room, as with a keyboard over a phone's page", () => {
    expect(stopsIn(120, 400)).toEqual({ block: 110, down: { low: 44, half: 36, full: 0 } });
    expect(stopsIn(20, 400).down).toEqual({ low: 0, half: 54, full: 0 });
  });

  it.each<[string, number, number, Height]>([
    ["where it is nearest", 400, 0, "half"],
    ["one further for a flick up", 380, -1.5, "full"],
    ["one further for a flick down", 400, 1.2, "low"],
  ])("rests %s", (_, at, speed, height) => {
    expect(restsAt(STOPS, at, speed)).toBe(height);
  });

  it("goes one up with each press on its handle, and from the top to the bottom", () => {
    expect((["low", "half", "full"] as const).map(afterHandle)).toEqual(["half", "full", "low"]);
  });

  it.each<[string, number, number, Height, number | null, boolean]>([
    ["up and down", 2, 9, "half", 0, true],
    ["sideways", 9, 2, "half", 0, false],
    ["up in the full sheet's list, which scrolls", 0, -9, "full", 0, false],
    ["down in it once it is at its top", 0, 9, "full", 0, true],
    ["down in it before that", 0, 9, "full", 40, false],
    ["down on the full sheet's head", 0, 9, "full", null, true],
  ])("follows a finger or not: %s", (_, right, down, height, scrolled, isIt) => {
    expect(isSheets({ right, down }, { height, scrolled })).toBe(isIt);
  });
});
