import { describe, expect, it } from "vitest";
import { tried } from "./words.ts";

describe("tried", () => {
  it("says how a try ended", () => {
    const ran = { exitCode: 0, problem: null, stdout: "", stderr: "" };
    expect([
      tried(ran),
      tried({ ...ran, exitCode: 3 }),
      tried({ ...ran, exitCode: null, problem: "a signal ended it" }),
    ]).toEqual([
      "It ran and ended well.",
      "It ran and ended with exit code 3.",
      "The try failed: a signal ended it.",
    ]);
  });
});
