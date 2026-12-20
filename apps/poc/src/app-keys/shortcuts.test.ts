import { describe, expect, it } from "vitest";
import { shortcutGroups } from "./shortcuts.ts";
import { APP_KEY_TABLE } from "./table.ts";

const labels = (filter: string, apple: boolean) =>
  shortcutGroups(filter, apple).flatMap(({ rows }) => rows.map((row) => row.label));

/** The caveat a row shows on Apple's keyboards or the others. */
const caveat = (apple: boolean, action: string) =>
  shortcutGroups("", apple)
    .flatMap((g) => g.rows)
    .find((r) => r.action === action)?.caveat;

describe("shortcutGroups", () => {
  it("lists every action unfiltered, grouped in the table's order, leaving out empty groups", () => {
    const groups = shortcutGroups("", false);
    expect(groups.map((g) => g.group)).toEqual(["Go", "Agent", "Shells"]);
    expect(groups.flatMap((g) => g.rows.map((r) => r.action))).toEqual(
      APP_KEY_TABLE.map((row) => row.action),
    );
  });

  it("keeps an action whose label holds the filter, whatever its case", () => {
    expect(labels("SHELL", false)).toEqual([
      "Previous shell",
      "Next shell",
      "New shell beside this agent",
      "Show or hide the shells",
    ]);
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
      caveat(true, "shell.new"),
      caveat(false, "agent.next"),
    ]).toEqual([
      "Chrome and Firefox open their developer tools on Ctrl+Shift+I.",
      undefined,
      "1Password fills a form on ⌘\\ while it is installed.",
      undefined,
    ]);
  });

  it("lists nothing for a filter nothing holds", () => {
    expect(shortcutGroups("zzz", false)).toEqual([]);
  });
});
