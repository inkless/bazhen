import { readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { describe, expect, it } from "vitest";
import { gateNames } from "./rerun-unacquired.ts";

describe("gateNames over CI's workflow", () => {
  it("finds every check that stands for other jobs, so an unacquired leg's run can be rerun", () => {
    const ci = readFileSync(
      fileURLToPath(new URL("../.github/workflows/ci.yml", import.meta.url)),
      "utf8",
    );

    expect([...gateNames(ci)].toSorted()).toEqual([
      "e2e",
      "falsify",
      "rust (linux)",
      "rust (macos)",
    ]);
  });
});
