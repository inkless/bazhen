import { describe, expect, it } from "vitest";
import { isOlder } from "./releases.ts";

describe("isOlder", () => {
  it("goes by each number as a number, and has a beta before what it is a beta of", () => {
    const pairs = [
      ["0.1.0-beta.2", "0.1.0-beta.10"],
      ["0.1.0-beta.10", "0.1.0"],
      ["0.1.0", "0.1.1-beta.1"],
      ["0.9.3", "0.10.0"],
    ] as const;
    expect(pairs.map(([one, next]) => [isOlder(one, next), isOlder(next, one)])).toEqual(
      pairs.map(() => [true, false]),
    );
    expect(isOlder("0.1.0", "0.1.0")).toBe(false);
  });

  it("is said of no build that isn't a release, on either side", () => {
    const pairs = [
      ["0.1.0-dev", "0.2.0"],
      ["0.1.0", "0.2.0-dev+4f41dd5"],
      ["0.1.0", '0.2.0"><a'],
    ] as const;
    expect(pairs.map(([app, bazhen]) => isOlder(app, bazhen))).toEqual(pairs.map(() => false));
  });
});
