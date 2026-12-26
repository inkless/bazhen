import { describe, expect, it } from "vitest";
import { Role, RolesResponse } from "./roles.ts";

describe("role schemas", () => {
  it("takes a role the user defined, and refuses one no file could be named", () => {
    expect(
      ["reviewer", "qa-2", "Lead", "-x", "a".repeat(33)].map((r) => Role.safeParse(r).success),
    ).toEqual([true, true, false, false, false]);
  });

  it("refuses a role list whose priority isn't a whole number", () => {
    const role = {
      key: "worker",
      title: "Worker",
      description: "",
      priority: 0.5,
      icon: null,
      color: null,
      prompt: "p",
      source: "builtin",
    };
    expect(RolesResponse.safeParse({ roles: [role], problems: [], notices: [] }).success).toBe(
      false,
    );
    expect(
      RolesResponse.safeParse({
        roles: [{ ...role, priority: -1 }],
        problems: [],
        notices: [],
      }).success,
    ).toBe(true);
  });
});
