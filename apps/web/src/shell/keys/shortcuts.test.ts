import { describe, expect, it } from "vitest";
import { APP_KEY_TABLE, DEFAULT_BINDINGS, KEY_GROUPS } from "./table.ts";
import { shortcutGroups } from "./shortcuts.ts";

const labels = (filter: string, apple: boolean) =>
  shortcutGroups(filter, apple, DEFAULT_BINDINGS).flatMap(({ rows }) =>
    rows.map((row) => row.label),
  );

/** The caveat a row shows on Apple's keyboards or the others. */
const caveat = (apple: boolean, action: string) =>
  shortcutGroups("", apple, DEFAULT_BINDINGS)
    .flatMap((g) => g.rows)
    .find((r) => r.id === action)?.caveat;

/** The row of `action` when it has `chords`, on Apple's keyboards or the others. */
const boundRow = (action: string, chords: string[], apple = false) =>
  shortcutGroups("", apple, [{ action, chords }])
    .flatMap((g) => g.rows)
    .find((r) => r.id === action);

/** The labels of the rows `filter` keeps, off a Mac. */
const found = (filter: string) =>
  shortcutGroups(filter, false, DEFAULT_BINDINGS)
    .flatMap((g) => g.rows)
    .map((r) => r.label);

describe("shortcutGroups", () => {
  it("lists every action unfiltered, grouped in the table's order, leaving out empty groups", () => {
    const groups = shortcutGroups("", false, DEFAULT_BINDINGS);
    expect(groups.map((g) => g.group)).toEqual([
      "Go",
      "Agent",
      "Shells",
      "View",
      "Outside a terminal: lists and views",
      "In Needs you",
    ]);
    const inTable = KEY_GROUPS.flatMap((group) => APP_KEY_TABLE.filter((r) => r.group === group));
    const actions = new Set<string>(inTable.map((row) => row.action));
    expect(groups.flatMap((g) => g.rows.map((r) => r.id)).filter((id) => actions.has(id))).toEqual([
      ...actions,
    ]);
  });

  it("keeps an action whose label holds the filter, whatever its case", () => {
    expect(labels("SHOW OR", false)).toEqual([
      "Show or hide the shell dock",
      "Show or hide the fleet",
      "Show or hide Details",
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
      { id: "goto", label: "Go to", chords: ["mod+j"], unreachable: [] },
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

  it("lists the lists' own keys: the fleet's rename after the app's, those of every list apart", () => {
    const groups = shortcutGroups("", false, DEFAULT_BINDINGS);
    const rows = (group: string) =>
      groups.find((g) => g.group === group)?.rows.map((r) => [r.label, r.chords]);
    expect([rows("Agent"), rows("Outside a terminal: lists and views")]).toEqual([
      [
        ["Start an agent", []],
        ["Previous agent", ["mod+arrowup"]],
        ["Next agent", ["mod+arrowdown"]],
        ["Back to the last agent", ["mod+;"]],
        ["Rename the selected agent (in the fleet list)", ["f2"]],
      ],
      [
        ["Move down or up (or ↓ ↑)", ["j", "k"]],
        ["Open", ["enter"]],
        ["Back to the terminal", ["escape"]],
        ["Go to Needs you", ["g", "n"]],
        ["Go to Tasks", ["g", "t"]],
      ],
    ]);
  });

  it("lists a Needs you card's keys in a group of their own", () => {
    const group = shortcutGroups("", false, DEFAULT_BINDINGS).find(
      (g) => g.group === "In Needs you",
    );
    expect(group?.rows.map((r) => [r.label, r.chords])).toEqual([
      ["Allow, or approve, the selected card", ["a"]],
      ["Deny", ["d"]],
      ["Reply, or ask for changes", ["r"]],
    ]);
  });

  it("finds keys pressed in turn by how they are drawn, not by one of them", () => {
    expect([found("g then"), found("gthent")]).toEqual([
      ["Go to Needs you", "Go to Tasks"],
      ["Go to Tasks"],
    ]);
  });

  it("keeps a list's key whatever keys.toml binds under its name", () => {
    expect(boundRow("fleet.rename", ["mod+j"])?.chords).toEqual(["f2"]);
  });

  it("says which app action takes a list's key first", () => {
    const groups = shortcutGroups("", false, [{ action: "goto", chords: ["f2", "j"] }]);
    const notes = groups.flatMap((g) => g.rows).filter((r) => /^(fleet\.rename|list\.)/.test(r.id));
    expect(notes.flatMap((r) => r.unreachable)).toEqual([
      "Go to has F2 too, and takes it first.",
      "Go to has J too, and takes it first.",
    ]);
  });
});
