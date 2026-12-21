import { describe, expect, it } from "vitest";
import { waited } from "./waited.ts";

const OPENED = "2026-12-20T10:00:00Z";
const after = (minutes: number) => Date.parse(OPENED) + minutes * 60_000;

describe("waited", () => {
  it("says how long an item has waited in the largest whole unit", () => {
    expect(
      [0.5, 1, 59, 60, 23 * 60 + 59, 24 * 60, 50 * 60].map((m) => waited(OPENED, after(m))),
    ).toEqual(["now", "1 min", "59 min", "1 h", "23 h", "1 d", "2 d"]);
  });
});
