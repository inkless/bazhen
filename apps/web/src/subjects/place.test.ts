import { describe, expect, it } from "vitest";
import { namedBy } from "./place.ts";

describe("how well a name fits what is typed", () => {
  it.each([
    ["lk214", "LK-214", 0],
    ["lk 214", "LK-214", 0],
    [" LK_214 ", "LK-214", 0],
    ["maclead", "mac-lead", 0],
    ["larkpnpm", "lark pnpm test", 1],
    ["lk21", "LK-214", 1],
    ["lead", "LK-lead", 2],
    ["c-le", "mac.lead", 2],
    ["lead lk", "LK-lead", 2],
    ["le-l", "LK-lead", 2],
    ["ead lk", "LK-lead", undefined],
    ["lead fern", "LK-lead", undefined],
    ["lk241", "LK-214", undefined],
    ["-", "LK-lead", 2],
    ["-", "lead", undefined],
    ["- lead", "LK-lead", 2],
    ["lead", "", undefined],
    [" ", "LK-lead", undefined],
  ])("finds by %j the name %j", (typed, name, fit) => {
    expect(namedBy(typed)(name)).toBe(fit);
  });
});
