import { afterEach, describe, expect, it, vi } from "vitest";
import { dayWord, versionWord } from "./new-version-words.ts";

afterEach(() => vi.unstubAllEnvs());

describe("versionWord", () => {
  it("leaves out only the last 0 of a version, and writes out any other", () => {
    const written = ["0.3.0", "0.10.0", "0.3.1", "0.3.10", "1.0.0", "0.3.0-beta.2"];
    expect(written.map(versionWord)).toEqual([
      "0.3",
      "0.10",
      "0.3.1",
      "0.3.10",
      "1.0",
      "0.3.0-beta.2",
    ]);
  });
});

describe("dayWord", () => {
  it("says the day itself, also where it is still the day before", () => {
    vi.stubEnv("TZ", "America/Los_Angeles");
    expect(dayWord("2027-02-14")).toMatch(/\b14\b.*2027/);
  });
});
