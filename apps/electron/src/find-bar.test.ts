import { describe, expect, it } from "vitest";
import {
  askedByKey,
  askedByLink,
  barPage,
  barRules,
  counts,
  isFields,
  placeIn,
} from "./find-bar.ts";

const VIEW = { width: 1000, height: 700 };

describe("the place of the bar that finds words", () => {
  it("is where its page says, larger as the page is zoomed", () => {
    const said = { x: 600, y: 100, width: 364 };
    expect([placeIn(said, VIEW, 1), placeIn({ ...said, x: 300 }, VIEW, 1.5)]).toEqual([
      { x: 600, y: 100, width: 364, height: 56 },
      { x: 450, y: 150, width: 546, height: 84 },
    ]);
  });

  it("stays within the page's own view, whatever the page says", () => {
    expect([
      placeIn({ x: -50, y: -9, width: 5000 }, VIEW, 1),
      placeIn({ x: 990, y: 9000, width: 364 }, VIEW, 1),
      placeIn({ x: 0, y: 0, width: -1 }, VIEW, 1),
    ]).toEqual([
      { x: 0, y: 0, width: 1000, height: 56 },
      { x: 636, y: 644, width: 364, height: 56 },
      { x: 0, y: 0, width: 0, height: 56 },
    ]);
  });

  it("is none where the page says none", () => {
    const said = [
      {},
      { x: 1, y: 2 },
      { x: "1", y: 2, width: 3 },
      { x: 1, y: Number.NaN, width: 3 },
    ];
    expect(said.map((one) => placeIn(one, VIEW, 1))).toEqual([null, null, null, null]);
  });
});

const PRESS = {
  key: "Enter",
  shift: false,
  control: false,
  alt: false,
  meta: false,
  isComposing: false,
};

describe("a press in the bar that finds words", () => {
  it("steps on Enter, back with Shift, and closes on Escape", () => {
    const presses = [PRESS, { ...PRESS, shift: true }, { ...PRESS, key: "Escape" }];
    expect(presses.map(askedByKey)).toEqual(["next", "previous", "close"]);
  });

  it("is left to the field, the page or the input method where it is none of these", () => {
    const presses = [
      { ...PRESS, key: "a" },
      { ...PRESS, control: true },
      { ...PRESS, alt: true },
      { ...PRESS, meta: true },
      { ...PRESS, isComposing: true },
    ];
    expect(presses.map(askedByKey)).toEqual([null, null, null, null, null]);
  });

  it("is the field's alone where it is Cmd with an arrow", () => {
    const arrow = { ...PRESS, key: "ArrowUp", meta: true };
    const presses = [
      arrow,
      { ...arrow, alt: true },
      { ...arrow, meta: false },
      { ...arrow, key: "k" },
    ];
    expect(presses.map(isFields)).toEqual([true, false, false, false]);
  });

  it("does on a button what the button says, and on nothing else", () => {
    expect(["next", "previous", "close", "add"].map(askedByLink)).toEqual([
      "next",
      "previous",
      "close",
      null,
    ]);
  });
});

describe("the look of the bar that finds words", () => {
  it("goes with the page's ground and zoom, and takes no other text for a colour", () => {
    expect(barRules("#282828", "light", 1.2)).toMatch(/--ground: #282828;[^]*zoom: 1\.2;/);
    expect(barRules("red; } * {", "dark", 1)).toContain("--ground: #111315;");
  });

  it("dims the steps but where something is found", () => {
    const found = ["2 of 9", "None", ""].map((count) => counts(count).includes('found", true)'));
    expect(found).toEqual([true, false, false]);
  });

  it("holds no script", () => {
    expect(decodeURIComponent(barPage())).not.toMatch(/<script|\son[a-z]+=/i);
  });
});
