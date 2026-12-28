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
      { code: "busy", busy, fields: [], closing: null },
      { code: "busy", busy: [], fields: [], closing: null },
      { code: "unavailable", busy: [], fields: [], closing: null },
      { code: undefined, busy: [], fields: [], closing: null },
      { code: undefined, busy: [], fields: [], closing: null },
    ]);
  });

  it("reads what is wrong with each field, and none from a list it can't read", () => {
    const fields = [{ field: "folder", message: "~/larc does not exist" }];
    const read = [fields, [{ field: "folder" }]].map(
      (said) => refusalOf({ problem: { code: "invalid_request", fields: said } }).fields,
    );
    expect(read).toEqual([fields, []]);
  });

  it("reads what finishes a close that stands, and none from what isn't words", () => {
    const read = ["Bazhen goes on.", true].map(
      (closing) => refusalOf({ problem: { code: "unavailable", closing } }).closing,
    );
    expect(read).toEqual(["Bazhen goes on.", null]);
  });
});
