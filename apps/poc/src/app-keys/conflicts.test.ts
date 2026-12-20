import { describe, expect, it } from "vitest";
import { browserKeeps, shadowedByApp, terminalChordOf } from "./conflicts.ts";
import { DEFAULT_BINDINGS } from "./table.ts";

describe("browserKeeps", () => {
  it("keeps a new tab, a closed tab back and the next tab, as each platform writes them", () => {
    const kept = ["mod+t", "mod+w", "mod+n", "meta+shift+t", "ctrl+tab"];
    expect(kept.map((c) => [browserKeeps(c, true), browserKeeps(c, false)])).toEqual([
      [true, true],
      [true, true],
      [true, true],
      [true, false],
      [true, true],
    ]);
  });

  it("keeps Firefox's private window, and its quit off a Mac", () => {
    expect([
      browserKeeps("meta+shift+p", true),
      browserKeeps("ctrl+shift+p", false),
      browserKeeps("ctrl+q", false),
      browserKeeps("ctrl+q", true),
    ]).toEqual([true, true, true, false]);
  });

  it("leaves the page a chord no tab or window takes, and one an app's key map refuses", () => {
    const left = ["mod+i", "mod+\\", "ctrl+t", "mod+shift+t"];
    expect(left.map((c) => browserKeeps(c, true))).toEqual([false, false, false, false]);
    expect(browserKeeps("mod+i", false)).toBe(false);
  });
});

describe("terminalChordOf", () => {
  it("names a key by what it types with Shift, as a terminal's chord does on a US layout", () => {
    expect([
      terminalChordOf("mod+;", false),
      terminalChordOf("mod+;", true),
      terminalChordOf("mod+i", false),
      terminalChordOf("mod+arrowup", true),
    ]).toEqual(["ctrl+shift+:", "meta+;", "ctrl+shift+i", "meta+arrowup"]);
  });

  it("is null for a chord an app's key map refuses", () => {
    expect(terminalChordOf("mod+shift+i", false)).toBeNull();
  });
});

describe("shadowedByApp", () => {
  it("says a key the app always answers is never the terminal's, and one it answers at times may not be", () => {
    const terminal = [
      { chord: "ctrl+shift+o", text: "a" },
      { chord: "ctrl+shift+arrowdown", text: "b" },
    ];
    expect(shadowedByApp(terminal, DEFAULT_BINDINGS, false).map((p) => p.problem)).toEqual([
      "the app's Tasks key takes it first, so the terminal never sees it",
      "the app's Next agent key takes it first while agents are listed, so the terminal may not see it",
    ]);
  });

  it("says nothing of a key unbound in keys.toml, a typed key, or a key no app key takes", () => {
    const terminal = [
      { chord: "ctrl+shift+o", text: null },
      { chord: "?", text: "a" },
      { chord: "ctrl+shift+u", text: "b" },
    ];
    expect(shadowedByApp(terminal, DEFAULT_BINDINGS, false)).toEqual([]);
  });
});
