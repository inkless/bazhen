import { describe, expect, it } from "vitest";
import type { Picked } from "./marks.ts";
import { type Hand, NOTHING_SHOWN, placesTo } from "./showing.ts";

const NAMES = {
  placeOf: (number: number, pick: Picked | null) => `${number}:${pick ?? "none"}`,
  handAt: (number: number, goes: boolean) => `${goes ? "to" : "at"} ${number}`,
};
const shown = (picks: Record<number, Picked>, hand: Hand | null = null) => ({
  picks: new Map(Object.entries(picks).map(([number, pick]) => [Number(number), pick])),
  hand,
});
const at = (number: number): Hand => ({ number, goes: false });
const to = (number: number): Hand => ({ number, goes: true });

describe("the places a page is sent to", () => {
  it("is one for an answer to the decision at hand, which that shows too", () => {
    expect(placesTo(shown({}, at(1)), shown({ 1: 2 }, at(1)), NAMES)).toEqual(["1:2"]);
    expect(placesTo(shown({}, at(1)), shown({ 2: 1 }, at(2)), NAMES)).toEqual(["2:1"]);
  });

  it("ends with the decision at hand, after the answers to others", () => {
    const now = shown({ 1: 1, 2: "words", 3: 2 }, at(2));
    expect(placesTo(NOTHING_SHOWN, now, NAMES)).toEqual(["1:1", "3:2", "2:words"]);
    const other = shown({ 1: 1 }, at(2));
    expect(placesTo(NOTHING_SHOWN, other, NAMES)).toEqual(["1:1", "at 2"]);
  });

  it("goes to a decision once each time the person does, also where it is at hand already", () => {
    const hand = to(2);
    expect(placesTo(shown({}, at(2)), shown({}, hand), NAMES)).toEqual(["to 2"]);
    expect(placesTo(shown({}, hand), shown({}, hand), NAMES)).toEqual([]);
    expect(placesTo(shown({}, hand), shown({}, to(2)), NAMES)).toEqual(["to 2"]);
    expect(placesTo(shown({}, hand), shown({ 1: 1 }, hand), NAMES)).toEqual(["1:1", "at 2"]);
  });

  it("ends at no decision's where none is at hand, as the last answered would look so", () => {
    expect(placesTo(NOTHING_SHOWN, shown({ 1: 2, 2: 1 }), NAMES)).toEqual(["1:2", "2:1", "at 0"]);
    expect(placesTo(shown({ 1: 2 }), shown({}), NAMES)).toEqual(["1:none", "at 0"]);
    expect(placesTo(shown({ 1: 2 }), shown({ 1: 2 }), NAMES)).toEqual([]);
  });

  it("clears what is taken back, and is none where nothing changed", () => {
    expect(placesTo(shown({ 1: 2 }, at(1)), shown({}, at(1)), NAMES)).toEqual(["1:none"]);
    expect(placesTo(shown({ 1: 2 }, at(1)), shown({ 1: 2 }, at(1)), NAMES)).toEqual([]);
  });
});
