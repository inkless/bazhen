import { describe, expect, it } from "vitest";
import { becomesNo, waited } from "./waited.ts";

const OPENED = "2026-12-20T10:00:00Z";
const after = (minutes: number) => Date.parse(OPENED) + minutes * 60_000;

describe("waited", () => {
  it("says how long an item has waited in the largest whole unit", () => {
    expect(
      [0.5, 1, 59, 60, 23 * 60 + 59, 24 * 60, 50 * 60].map((m) => waited(OPENED, after(m))),
    ).toEqual(["now", "1 min", "59 min", "1 h", "23 h", "1 d", "2 d"]);
  });
});

const at = (day: number, hour: number, minute: number) => new Date(2026, 11, day, hour, minute);
const time = (date: Date) =>
  new Intl.DateTimeFormat(undefined, { timeStyle: "short" }).format(date);

describe("becomesNo", () => {
  it("says the time by the reader's clock, and tomorrow for one past midnight", () => {
    const [soon, late] = [at(20, 14, 32), at(21, 0, 10)];
    expect([
      becomesNo(soon.toISOString(), at(20, 14, 2).getTime()),
      becomesNo(late.toISOString(), at(20, 23, 40).getTime()),
    ]).toEqual([`Becomes “no” at ${time(soon)}`, `Becomes “no” at ${time(late)} tomorrow`]);
  });

  it("says nothing once the time is past, as on a screen that lost its daemon", () => {
    const past = at(20, 23, 50);
    expect([
      becomesNo(past.toISOString(), past.getTime()),
      becomesNo(past.toISOString(), at(21, 8, 0).getTime()),
    ]).toEqual([null, null]);
  });
});
