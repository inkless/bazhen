import { describe, expect, it } from "vitest";
import { timesOf, WHENS } from "./when.ts";

const local = (...at: [number, number, number, number?, number?]) => new Date(...at).toISOString();

describe("timesOf", () => {
  it("counts days from midnight where the person is, and the last ones back from now", () => {
    const now = new Date(2026, 2, 1, 9, 30).getTime();
    expect(Object.fromEntries(WHENS.map(({ id }) => [id, timesOf(id, now)]))).toEqual({
      any: {},
      today: { since: local(2026, 2, 1) },
      yesterday: { since: local(2026, 1, 28), before: local(2026, 2, 1) },
      week: { since: new Date(now - 7 * 86_400_000).toISOString() },
      month: { since: new Date(now - 30 * 86_400_000).toISOString() },
      older: { before: new Date(now - 30 * 86_400_000).toISOString() },
    });
  });
});
