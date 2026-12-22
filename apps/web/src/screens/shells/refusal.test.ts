import { describe, expect, it } from "vitest";
import { refusalOf } from "./refusal.ts";
import { wireId } from "./shells.fixture.ts";

describe("refusalOf", () => {
  it("reads a refusal's code and the program found in this shell, and neither from another failure", () => {
    const id = wireId("term", 1);
    const busy = [
      { terminalId: wireId("term", 2), program: "make" },
      { terminalId: id, program: "vim" },
    ];
    expect([
      refusalOf({ problem: { code: "busy", busy } }, id),
      refusalOf({ problem: { code: "unavailable" } }, id),
      refusalOf(new Error("away"), id),
      refusalOf(null, id),
    ]).toEqual([
      { code: "busy", program: "vim" },
      { code: "unavailable", program: null },
      { code: undefined, program: null },
      { code: undefined, program: null },
    ]);
  });
});
