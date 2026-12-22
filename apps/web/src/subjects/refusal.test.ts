import { describe, expect, it } from "vitest";
import { refusalOf } from "./refusal.ts";
import { wireId } from "./subjects.fixture.ts";

const terminalId = wireId("term", 1);

describe("refusalOf", () => {
  it("reads a refusal's code and every program found, and no program from a list it can't read", () => {
    const busy = [{ terminalId, program: "vim" }];
    expect([
      refusalOf({ problem: { code: "busy", busy } }),
      refusalOf({ problem: { code: "busy", busy: [{ program: "vim" }] } }),
      refusalOf({ problem: { code: "unavailable" } }),
      refusalOf(new Error("away")),
      refusalOf(null),
    ]).toEqual([
      { code: "busy", busy },
      { code: "busy", busy: [] },
      { code: "unavailable", busy: [] },
      { code: undefined, busy: [] },
      { code: undefined, busy: [] },
    ]);
  });
});
