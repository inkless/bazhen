import { describe, expect, it } from "vitest";

import { LEAST_MS, TEARDOWN_MS, runTimeLimit, timeLimit } from "./e2e-time-limit.ts";

const NOW = Date.UTC(2026, 11, 14, 12, 0, 0);
const seconds = (ms: number) => ms / 1000;

describe("timeLimit", () => {
  it("is what the deadline leaves less the teardown's reserve", () => {
    const deadline = seconds(NOW) + 10 * 60;
    expect(timeLimit(deadline, NOW)).toBe(10 * 60_000 - TEARDOWN_MS);
  });

  it("is no limit when nothing set a deadline", () => {
    expect(timeLimit(undefined, NOW)).toBe(0);
  });

  it("refuses to start with less than a minute left for the tests", () => {
    const deadline = seconds(NOW + TEARDOWN_MS + LEAST_MS - 1000);
    expect(() => timeLimit(deadline, NOW)).toThrow("leaves the tests 59 s");
  });

  it("starts with a minute left for the tests", () => {
    const deadline = seconds(NOW + TEARDOWN_MS + LEAST_MS);
    expect(() => timeLimit(deadline, NOW)).not.toThrow();
  });

  it("refuses a deadline already past rather than run with no limit", () => {
    expect(() => timeLimit(seconds(NOW) - 5, NOW)).toThrow("leaves the tests");
  });
});

describe("runTimeLimit", () => {
  const unset = { chosen: undefined, deadline: undefined, onActions: false };

  it("refuses a run on GitHub Actions that no deadline was set for", () => {
    expect(() => runTimeLimit({ ...unset, onActions: true }, NOW)).toThrow(
      "BZ_E2E_DEADLINE is unset",
    );
  });

  it("leaves a run elsewhere with no deadline unlimited", () => {
    expect(runTimeLimit(unset, NOW)).toBe(0);
  });

  it("keeps the limit an earlier evaluation chose", () => {
    expect(runTimeLimit({ ...unset, chosen: "123000" }, NOW)).toBe(123_000);
  });

  it("refuses an inherited limit of none on GitHub Actions", () => {
    expect(() => runTimeLimit({ ...unset, chosen: "000", onActions: true }, NOW)).toThrow(
      "BZ_E2E_TIME_LIMIT is 000, no limit",
    );
  });

  it("refuses a chosen limit that isn't a number of milliseconds", () => {
    expect(() => runTimeLimit({ ...unset, chosen: "ten minutes" }, NOW)).toThrow(
      "BZ_E2E_TIME_LIMIT is ten minutes",
    );
  });

  it("refuses a deadline that isn't seconds since the epoch", () => {
    expect(() => runTimeLimit({ ...unset, deadline: "soon" }, NOW)).toThrow(
      "BZ_E2E_DEADLINE is soon",
    );
  });

  it("takes the limit the deadline leaves", () => {
    const deadline = String(seconds(NOW) + 10 * 60);
    expect(runTimeLimit({ ...unset, deadline }, NOW)).toBe(10 * 60_000 - TEARDOWN_MS);
  });
});
