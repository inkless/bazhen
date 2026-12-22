import { describe, expect, it } from "vitest";
import { checkShellName } from "./shell-name.ts";

describe("checkShellName", () => {
  it("reads an empty name as taking the name away", () => {
    expect(["", "sync log"].map(checkShellName)).toEqual([{ name: null }, { name: "sync log" }]);
  });

  it("refuses a name over 80 characters", () => {
    expect([80, 81].map((length) => "problem" in checkShellName("a".repeat(length)))).toEqual([
      false,
      true,
    ]);
  });
});
