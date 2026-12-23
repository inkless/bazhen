import { describe, expect, it } from "vitest";
import { ANSWERED_QUERIES } from "../../apps/web/src/terminal/queries.ts";
import { PROBE_QUERIES } from "./key-queries.ts";

describe("the key probe's queries", () => {
  it("are the ones the web keeps xterm.js from answering, one of each, in its order", () => {
    expect(PROBE_QUERIES).toEqual(ANSWERED_QUERIES.map((query) => query.asked));
  });
});
