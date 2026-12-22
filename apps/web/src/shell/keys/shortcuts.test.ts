import { describe, expect, it } from "vitest";
import { APP_KEY_TABLE, DEFAULT_BINDINGS } from "./table.ts";
import { shortcutGroups } from "./shortcuts.ts";

const labels = (filter: string, apple: boolean) =>
  shortcutGroups(filter, apple, DEFAULT_BINDINGS).flatMap(({ rows }) =>
    rows.map((row) => row.label),
  );

/** The caveat a row shows on Apple's keyboards or the others. */
const caveat = (apple: boolean, action: string) =>
  shortcutGroups("", apple, DEFAULT_BINDINGS)
    .flatMap((g) => g.rows)
    .find((r) => r.action === action)?.caveat;

/** The row of `action` when it has `chords`, on Apple's keyboards or the others. */
const boundRow = (action: string, chords: string[], apple = false) =>
  shortcutGroups("", apple, [{ action, chords }])
    .flatMap((g) => g.rows)
    .find((r) => r.action === action);

describe("shortcutGroups", () => {
  it("lists every action unfiltered, grouped in the table's order, leaving out empty groups", () => {
    const groups = shortcutGroups("", false, DEFAULT_BINDINGS);
    expect(groups.map((g) => g.group)).toEqual(["Go", "Agent", "View"]);
    expect(groups.flatMap((g) => g.rows.map((r) => r.action))).toEqual(
      APP_KEY_TABLE.map((row) => row.action),
    );
  });

  it("keeps an action whose label holds the filter, whatever its case", () => {
    expect(labels("SHOW OR", false)).toEqual(["Show or hide the fleet", "Show or hide Details"]);
  });

  it("keeps an action whose keys, as drawn for the platform shown, hold the filter", () => {
    expect([
      labels("ctrl+shift+i", false),
      labels("⌘I", true),
      labels("ctrl+shift+i", true),
    ]).toEqual([["Needs you"], ["Needs you"], []]);
  });

  it("gives a row the caveat of the platform shown, and none where it has none there", () => {
    expect([
      caveat(false, "needs-you"),
      caveat(true, "needs-you"),
      caveat(false, "fleet.focus"),
      caveat(true, "fleet.toggle"),
      caveat(true, "details.toggle"),
    ]).toEqual([
      "Chrome and Firefox open their developer tools on Ctrl+Shift+I.",
      undefined,
      "Firefox opens its network monitor on Ctrl+Shift+E.",
      undefined,
      "Chrome opens its bookmark manager on ⌘⌥B.",
    ]);
  });

  it("lists nothing for a filter nothing holds", () => {
    expect(shortcutGroups("zzz", false, DEFAULT_BINDINGS)).toEqual([]);
  });

  it("draws the keys an action is bound to, and drops a default's caveat with the default", () => {
    expect([boundRow("goto", ["mod+j"]), boundRow("goto", ["mod+j", "mod+k"])?.caveat]).toEqual([
      { action: "goto", label: "Go to", chords: ["mod+j"], unreachable: [] },
      "Firefox opens its web console on Ctrl+Shift+K.",
    ]);
  });

  it("says why a key the browser keeps, or F6, never reaches the app", () => {
    expect([
      boundRow("goto", ["mod+t"])?.unreachable,
      boundRow("goto", ["mod+t"], true)?.unreachable,
      boundRow("goto", ["mod+p"], false)?.unreachable,
      boundRow("goto", ["mod+p"], true)?.unreachable,
      boundRow("goto", ["f6"])?.unreachable,
    ]).toEqual([
      ["The browser keeps Ctrl+Shift+T for its tabs and windows."],
      ["The browser keeps ⌘T for its tabs and windows."],
      ["The browser keeps Ctrl+Shift+P for its tabs and windows."],
      [],
      ["F6 moves between the parts of the page."],
    ]);
  });
});
