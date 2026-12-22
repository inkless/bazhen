import { describe, expect, it } from "vitest";
import type { StreamStatus } from "../client/terminal-stream.ts";
import { drivenWords, wellWords } from "./words.ts";

const attached = (over: object = {}): StreamStatus => ({
  kind: "attached",
  driving: false,
  driven: null,
  late: false,
  ...over,
});
const GRID = { cols: 46, rows: 31 };

describe("who a terminal is driven from", () => {
  it("names the device and the grid it gave the terminal", () => {
    expect(drivenWords(attached({ driven: { device: "Phone" } }), GRID)).toBe(
      "Driven from Phone · 46×31",
    );
  });

  it("says another view when the driver's device has no name", () => {
    expect(drivenWords(attached({ driven: { device: null } }), null)).toBe(
      "Driven from another view",
    );
  });

  it("is said only by an attached view while another drives", () => {
    const views = [
      attached({ driving: true, driven: { device: "Phone" } }),
      attached(),
      { kind: "reconnecting" },
    ] satisfies StreamStatus[];
    expect(views.map((status) => drivenWords(status, GRID))).toEqual([null, null, null]);
  });
});

describe("what the well says over the screen", () => {
  it("is nothing while the view is attached and the daemon answers", () => {
    expect([wellWords(attached()), wellWords(attached({ driving: true }))]).toEqual([null, null]);
  });

  it("is that the connection is being checked, where keys typed now may go nowhere", () => {
    expect(wellWords(attached({ driving: true, late: true }))).toBe("Checking the connection…");
  });

  it("is why the view ended, with the daemon's own words when it refused", () => {
    expect([
      wellWords({ kind: "ended", why: "closed" }),
      wellWords({ kind: "ended", why: "refused", message: "no such terminal" }),
    ]).toEqual(["The terminal has closed.", "The daemon refused this view: no such terminal"]);
  });
});
