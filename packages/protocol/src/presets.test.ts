import { describe, expect, it } from "vitest";
import { Preset, PresetsResponse } from "./presets.ts";

describe("role schemas", () => {
  it("takes a role the user defined, and refuses one no file could be named", () => {
    expect(
      ["reviewer", "qa-2", "Lead", "-x", "a".repeat(33)].map((r) => Preset.safeParse(r).success),
    ).toEqual([true, true, false, false, false]);
  });

  it("refuses a role list whose priority isn't a whole number", () => {
    const preset = {
      key: "worker",
      title: "Worker",
      description: "",
      priority: 0.5,
      icon: null,
      color: null,
      prompt: "p",
      source: "builtin",
    };
    expect(
      PresetsResponse.safeParse({ presets: [preset], problems: [], notices: [] }).success,
    ).toBe(false);
    expect(
      PresetsResponse.safeParse({
        presets: [{ ...preset, priority: -1 }],
        problems: [],
        notices: [],
      }).success,
    ).toBe(true);
  });
});
