import { describe, expect, it } from "vitest";
import { namedBy, wordedBy } from "./place.ts";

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
    ["foobar", "foo-bar-2", 1],
    ["foobar 2", "foo-bar-notes-2", 2],
    ["notes foobar", "foo-bar-notes", 2],
    ["notes foobar", "food-bar-notes", undefined],
  ])("finds by %j the name %j", (typed, name, fit) => {
    expect(namedBy(typed)(name)).toBe(fit);
  });
});

describe("whether a name has the words typed", () => {
  it.each([
    ["foobar", "The foo-bar, drawn anew", true],
    ["foob", "The foo-bar, drawn anew", true],
    ["anew foobar", "The foo-bar, drawn anew", true],
    ["bardrawn", "The foo-bar, drawn anew", true],
    ["foo-bar", "The foobar", true],
    ["step 2", "The step2 notes", true],
    ["dont", "Don't foo", true],
    ["oobar", "The foo-bar, drawn anew", false],
    ["foo new", "The foo-bar, drawn anew", false],
    ["ab", "a-b", false],
    ["plans", "plan-scroll", false],
    ["plansc", "plan-scroll", true],
    ["apps", "The app's look", true],
    ['"foobar"', "The foo-bar", false],
    ["#12", "c 12", false],
    ["", "The foo-bar", false],
    ["- .", "The foo-bar", false],
  ])("for %j in %j says %j", (typed, name, has) => {
    expect(wordedBy(typed)(name)).toBe(has);
  });
});
