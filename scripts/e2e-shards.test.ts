import { describe, expect, it } from "vitest";

import { emptyShard } from "./e2e-shards.ts";

describe("emptyShard", () => {
  it("fails a shard that was dealt no tests, saying so", () => {
    expect(emptyShard({ current: 2, total: 2 }, 0)).toBe(
      "shard 2 of 2 was dealt no tests, so it checked nothing",
    );
  });

  it("leaves a shard that was dealt tests to their results", () => {
    expect(emptyShard({ current: 2, total: 2 }, 1)).toBeUndefined();
  });

  it("leaves an unsharded run to Playwright, which fails one with no tests itself", () => {
    expect(emptyShard(null, 0)).toBeUndefined();
  });
});
