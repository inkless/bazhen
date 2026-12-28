import { describe, expect, it } from "vitest";
import { countIn } from "./title.ts";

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
