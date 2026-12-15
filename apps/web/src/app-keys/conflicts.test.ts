import { describe, expect, it } from "vitest";
import { browserKeeps, terminalChordOf } from "./conflicts.ts";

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
