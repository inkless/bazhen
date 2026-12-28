import { describe, expect, it } from "vitest";
import { countIn, titleOf } from "./title.ts";

describe("countIn", () => {
  it("reads the count the page puts ahead of its title", () => {
    expect([countIn("(2) Bazhen"), countIn("(14) Bazhen")]).toEqual([2, 14]);
  });

  it("counts no more than 999", () => {
    expect([countIn("(999) Bazhen"), countIn(`(${"9".repeat(400)}) Bazhen`)]).toEqual([999, 999]);
  });

  it.each(["Bazhen", "", "Bazhen (2)", "(two) Bazhen", "(2)Bazhen", "(-2) Bazhen", "() Bazhen"])(
    "counts nothing in %j",
    (title) => {
      expect(countIn(title)).toBe(0);
    },
  );
});

describe("the title of a computer the person renamed", () => {
  it("has the name it goes by here, and a count that is read as the page's is", () => {
    expect([titleOf("Work", 0), titleOf("Work", 2)]).toEqual([
      "Work · Bazhen",
      "(2) Work · Bazhen",
    ]);
    expect(countIn(titleOf("Work", 2))).toBe(2);
  });
});
