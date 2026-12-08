import { describe, expect, it } from "vitest";
import { HARNESS_IDS } from "./gen/constants.ts";
import * as generated from "./gen/protocol.ts";
import { HarnessId, Id } from "./ids.ts";

describe("Id", () => {
  it("accepts a prefixed UUIDv7 and rejects any other well-formed hex", () => {
    expect([
      Id("term").safeParse("term_019a7b2c3d4e7f00a1b2c3d4e5f60718").success,
      Id("term").safeParse(`term_${"0".repeat(32)}`).success,
    ]).toEqual([true, false]);
  });

  it("rejects an id with another prefix", () => {
    expect(Id("agent").safeParse("term_019a7b2c3d4e7f00a1b2c3d4e5f60718").success).toBe(false);
  });
});

describe("HarnessId", () => {
  it("is the list Rust emits, in its order", () => {
    expect(HarnessId.options).toEqual([...HARNESS_IDS]);
  });

  it("lists what the generated schema does, so no harness is named twice by hand", () => {
    expect(HarnessId.options).toEqual(generated.HarnessId.options);
  });
});
