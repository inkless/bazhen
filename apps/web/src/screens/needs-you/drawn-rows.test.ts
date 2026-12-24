import { describe, expect, it } from "vitest";
import { placeRows } from "./drawn-rows.ts";
import { needRow } from "./needs.fixture.ts";

const idsOf = (ids: string) => ids.split("");
const rowsOf = (ids: string) => idsOf(ids).map((id) => needRow(id));

describe("placeRows", () => {
  it.each([
    ["after the row it followed", "abc", "ac", "b", "abc"],
    ["after the nearest one left, where that has gone too", "abcd", "ad", "c", "acd"],
    ["first, where it was first", "abc", "bc", "a", "abc"],
    ["first, where it was never drawn", "", "ab", "c", "cab"],
    ["in their own order, where two in a row are held", "abcd", "ad", "cb", "abcd"],
    ["once, where it is open still", "ab", "ab", "a", "ab"],
    ["below rows new since", "ab", "na", "b", "nab"],
  ])("draws a held row %s", (_, before, open, held, drawn) => {
    const placed = placeRows(idsOf(before), rowsOf(open), rowsOf(held));
    expect(placed.map(({ id }) => id).join("")).toBe(drawn);
  });
});
