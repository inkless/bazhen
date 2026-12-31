import { describe, expect, it } from "vitest";
import { APP_KEY_TABLE, DEFAULT_BINDINGS, KEY_GROUPS } from "./table.ts";
import { DEFAULT_KEY_MAP, type KeyMap } from "../../terminal/keymap.ts";
import { shortcutGroups } from "./shortcuts.ts";

const groupsOf = (
  filter: string,
  apple: boolean,
  bindings: Parameters<typeof shortcutGroups>[2],
  keyMap: KeyMap = DEFAULT_KEY_MAP,
) => shortcutGroups(filter, apple, bindings, keyMap, false);

const labels = (filter: string, apple: boolean) =>
  groupsOf(filter, apple, DEFAULT_BINDINGS).flatMap(({ rows }) => rows.map((row) => row.label));

/** The caveat a row shows on Apple's keyboards or the others. */
const caveat = (apple: boolean, action: string) =>
  groupsOf("", apple, DEFAULT_BINDINGS)
    .flatMap((g) => g.rows)
    .find((r) => r.id === action)?.caveat;

/** The row of `action` when it has `chords`, on Apple's keyboards or the others. */
const boundRow = (action: string, chords: string[], apple = false) =>
  groupsOf("", apple, [{ action, chords }])
    .flatMap((g) => g.rows)
    .find((r) => r.id === action);

/** The labels of the rows `filter` keeps, off a Mac. */
const found = (filter: string) =>
  groupsOf(filter, false, DEFAULT_BINDINGS)
    .flatMap((g) => g.rows)
    .map((r) => r.label);

const hasTerminalGroup = (keyMap: KeyMap) =>
  groupsOf("", false, DEFAULT_BINDINGS, keyMap).some((g) => g.group === "In a terminal");

describe("shortcutGroups", () => {
  it("lists every action unfiltered, grouped in the table's order, leaving out empty groups", () => {
    const groups = groupsOf("", false, DEFAULT_BINDINGS);
    expect(groups.map((g) => g.group)).toEqual([
      "Go",
      "Agent",
      "Shells",
      "View",
      "In a terminal",
      "In lists",
      "In Needs you",
    ]);
    const inTable = KEY_GROUPS.flatMap((group) => APP_KEY_TABLE.filter((r) => r.group === group));
    const actions = new Set<string>(
      inTable.map(({ action }) => action.replace(/^project\.\d$/, "projects")),
    );
    expect(groups.flatMap((g) => g.rows.map((r) => r.id)).filter((id) => actions.has(id))).toEqual([
      ...actions,
    ]);
  });

  it("lists the projects' keys as one row, from the first to the last, while they are the defaults", () => {
    const row = groupsOf("", false, DEFAULT_BINDINGS)
      .flatMap((g) => g.rows)
      .find((r) => r.id === "projects");
    expect(row).toEqual({
      id: "projects",
      label: "Switch to project 1 to 9",
      chords: ["mod+1"],
      through: ["mod+9"],
      unreachable: [],
    });
  });

  it("lists each project's key once one of them is another, and those alone that the filter keeps", () => {
    const others = DEFAULT_BINDINGS.filter(({ action }) => action !== "project.2");
    const own = [{ action: "project.2", chords: ["alt+2"] }, ...others];
    const ids = groupsOf("project", false, own).flatMap((g) => g.rows.map((r) => r.id));
    const kept = (filter: string) =>
      groupsOf(filter, false, DEFAULT_BINDINGS).flatMap((g) => g.rows.map((r) => r.id));
    expect([ids, kept("project 3"), kept("project 1 to 9")]).toEqual([
      ["all", 1, 2, 3, 4, 5, 6, 7, 8, 9].map((place) => `project.${place}`),
      ["project.3"],
      ["projects"],
    ]);
  });

  it("keeps an action whose label holds the filter, whatever its case", () => {
    expect(labels("SHOW OR", false)).toEqual([
      "Show or hide the shell dock",
      "Show or hide the fleet",
      "Show or hide Details",
      "Show or hide what an agent changed",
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
      caveat(true, "projects"),
      caveat(false, "tasks"),
      caveat(false, "notebook"),
      caveat(true, "notebook"),
      caveat(true, "fleet.toggle"),
      caveat(true, "details.toggle"),
    ]).toEqual([
      "Chrome and Firefox open their developer tools on Ctrl+Shift+I.",
      undefined,
      "In a tab, a browser may go to another of its tabs on ⌘1 to ⌘9.",
      "Chrome opens its bookmarks on Ctrl+Shift+O, and Firefox its library.",
      "Firefox opens a private window on Ctrl+Shift+P, and the page never gets it.",
      undefined,
      undefined,
      "Chrome opens its bookmark manager on ⌘⌥B.",
    ]);
  });

  it("lists nothing for a filter nothing holds", () => {
    expect(groupsOf("zzz", false, DEFAULT_BINDINGS)).toEqual([]);
  });

  it("draws the keys an action is bound to, and drops a default's caveat with the default", () => {
    expect([boundRow("goto", ["mod+j"]), boundRow("goto", ["mod+j", "mod+k"])?.caveat]).toEqual([
      { id: "goto", label: "Go to", chords: ["mod+j"], unreachable: [] },
      "Firefox opens its web console on Ctrl+Shift+K.",
    ]);
  });

  it("lists both defaults of the shell dock, and warns of the one a browser takes", () => {
    const console = "Chrome opens its console on Ctrl+Shift+J, and Firefox its browser console.";
    const byDefault = groupsOf("", false, DEFAULT_BINDINGS)
      .flatMap((g) => g.rows)
      .find((r) => r.id === "dock.toggle");
    expect([
      [byDefault?.chords, byDefault?.caveat],
      boundRow("dock.toggle", ["ctrl+`"])?.caveat,
      boundRow("dock.toggle", ["mod+j"])?.caveat,
    ]).toEqual([[["ctrl+`", "mod+j"], console], undefined, console]);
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
      [],
      [],
      ["F6 moves between the parts of the page."],
    ]);
  });

  it("says in the desktop window that no browser keeps a key, nor may take one", () => {
    const own = [{ action: "goto", chords: ["mod+k", "mod+t"] }];
    const row = (desktop: boolean) =>
      shortcutGroups("go to", false, own, new Map([["ctrl+t", "x"]]), desktop)
        .flatMap((g) => g.rows)
        .find(({ id }) => id === "goto");
    expect([row(false), row(true)]).toEqual([
      expect.objectContaining({
        caveat: "Firefox opens its web console on Ctrl+Shift+K.",
        unreachable: ["The browser keeps Ctrl+Shift+T for its tabs and windows."],
      }),
      { id: "goto", label: "Go to", chords: ["mod+k", "mod+t"], unreachable: [] },
    ]);
  });

  it("lists the way back to the terminal with the app's, and a screen's list's keys apart", () => {
    const groups = groupsOf("", false, DEFAULT_BINDINGS);
    const rows = (group: string) =>
      groups.find((g) => g.group === group)?.rows.map((r) => [r.label, r.chords]);
    expect([rows("Go"), rows("In lists")]).toEqual([
      [
        ["Go to", ["mod+k"]],
        ["Needs you", ["mod+i"]],
        ["Tasks", ["mod+o"]],
        ["Find a file in the Notebook", ["mod+p"]],
        ["All projects", ["mod+0"]],
        ["Switch to project 1 to 9", ["mod+1"]],
        ["Keyboard shortcuts", ["mod+/", "?"]],
        ["Settings", ["mod+,"]],
        ["Spending", []],
        ["Back", ["mod+["]],
        ["Forward", ["mod+]"]],
        ["Back to the terminal", ["escape"]],
        ["Next part of the page, or the one before", ["f6", "shift+f6"]],
      ],
      [
        ["Move down or up (or ↓ ↑)", ["j", "k"]],
        ["Open", ["enter"]],
      ],
    ]);
  });

  it("lists a Needs you card's keys in a group of their own", () => {
    const group = groupsOf("", false, DEFAULT_BINDINGS).find((g) => g.group === "In Needs you");
    expect(group?.rows.map((r) => [r.label, r.chords])).toEqual([
      ["Move down or up, and on to the next card", ["arrowdown", "arrowup"]],
      ["The same, but past a box for words (or → ←)", ["j", "k", "arrowright", "arrowleft"]],
      ["Next card, and from the last the first", ["tab"]],
      ["Card before, and from the first the last", ["shift+tab"]],
      ["Do what the cursor is on", ["enter"]],
      ["Pick that answer, or tick it", ["1"]],
      ["Write an answer, or why you deny", ["r"]],
      ["Send what is picked and written, beside a page too", ["ctrl+enter"]],
      ["Stop writing", ["escape"]],
      ["Allow, or approve", ["a"]],
      ["Deny, or dismiss", ["d"]],
      ["Open the page it asks about", ["o"]],
      ["Open the agent's terminal", ["t"]],
      ["A page down, or up with Shift", ["space", "shift+space"]],
    ]);
  });

  it("lists what sends an answer with ⌘ on Apple's keyboards, and what takes it first there", () => {
    const rows = groupsOf("", true, [{ action: "goto", chords: ["mod+enter"] }]).flatMap(
      (g) => g.rows,
    );
    const row = rows.find(({ id }) => id === "answer.send");
    expect([row?.chords, row?.unreachable]).toEqual([
      ["meta+enter"],
      ["Go to has ⌘↵ too, and takes it first."],
    ]);
  });

  it("names no key of the fleet's list", () => {
    expect([found("rename"), found("fleet"), found("f2")]).toEqual([
      [],
      ["Show or hide the fleet"],
      [],
    ]);
  });

  it("keeps a list's key whatever config.toml binds under its name", () => {
    expect(boundRow("list.open", ["mod+j"])?.chords).toEqual(["enter"]);
  });

  it("says which app action takes a list's key first", () => {
    const groups = groupsOf("", false, [{ action: "goto", chords: ["escape", "j"] }]);
    const notes = groups.flatMap((g) => g.rows).filter((r) => /^(page|list)\./.test(r.id));
    expect(notes.flatMap((r) => r.unreachable)).toEqual([
      "Go to has Esc too, and takes it first.",
      "Go to has J too, and takes it first.",
    ]);
  });

  it("lists what a terminal's chords send, and never the person's own text", () => {
    const keyMap = new Map([
      ["shift+enter", "\x1b\r"],
      ["meta+.", "\x1b"],
      ["ctrl+enter", "s3cret"],
      ["ctrl+j", ""],
    ]);
    const group = groupsOf("", false, DEFAULT_BINDINGS, keyMap).find(
      (g) => g.group === "In a terminal",
    );
    expect(group?.rows.map((r) => [r.label, r.chords, r.unreachable])).toEqual([
      ["New line", ["shift+enter"], []],
      ["Escape", ["meta+."], []],
      ["Sends your text", ["ctrl+enter"], []],
      ["Sends nothing", ["ctrl+j"], []],
    ]);
    expect(JSON.stringify(group)).not.toContain("s3cret");
  });

  it("has the terminal's group only while a chord is bound", () => {
    expect([hasTerminalGroup(new Map([["ctrl+j", "x"]])), hasTerminalGroup(new Map())]).toEqual([
      true,
      false,
    ]);
  });

  it.each([
    ["ctrl+shift+k", false, ["The app takes it first, for Go to."]],
    ["ctrl+shift+?", false, ["The app takes it first, for Keyboard shortcuts."]],
    ["ctrl+shift+}", false, ["The app takes it first, for Forward."]],
    [
      "ctrl+shift+:",
      false,
      [
        "The app takes it first, for Back to the last agent, once another agent has been shown, while it is live.",
      ],
    ],
    ["ctrl+shift+k", true, []],
    ["meta+k", true, ["The app takes it first, for Go to."]],
    ["ctrl+t", false, ["The browser keeps Ctrl+T for its tabs and windows."]],
    ["meta+shift+{", true, ["The browser keeps ⇧⌘{ for its tabs and windows."]],
    ["meta+shift+}", true, ["The browser keeps ⇧⌘} for its tabs and windows."]],
    ["?", false, []],
    ["f6", false, []],
  ])("says what takes a terminal's %s first, on a Mac %s", (chord, apple, why) => {
    const row = groupsOf("", apple, DEFAULT_BINDINGS, new Map([[chord, "x"]]))
      .flatMap((g) => g.rows)
      .find((r) => r.id === `terminal.${chord}`);
    expect(row?.unreachable).toEqual(why);
  });
});
