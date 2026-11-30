import { describe, expect, it } from "vitest";
import { isMain } from "./is-main.ts";

describe("isMain", () => {
  it("trusts import.meta.main when Node provides it", () => {
    expect([isMain({ main: true }), isMain({ main: false }), isMain(import.meta)]).toEqual([
      true,
      false,
      false,
    ]);
  });
});
