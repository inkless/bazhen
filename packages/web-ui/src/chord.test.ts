import { chordCases } from "@bazhen/protocol/web";
import { describe, expect, it } from "vitest";
import { NAMED_KEYS } from "./keys.ts";
import { chordLabel } from "./chord.ts";

describe("chordLabel", () => {
  it("draws mod as Command on Apple's platforms", () => {
    expect(chordLabel("mod+k", true)).toEqual({ shown: "⌘K", spoken: "Command K" });
  });

  it("draws mod as Control and Shift elsewhere, leaving Control and a letter to the terminal", () => {
    expect(chordLabel("mod+k", false)).toEqual({
      shown: "Ctrl+Shift+K",
      spoken: "Control Shift K",
    });
  });

  it("orders modifiers Control, Option, Shift, Command however the chord wrote them", () => {
    expect(chordLabel("meta+shift+alt+ctrl+x", true)).toEqual({
      shown: "⌃⌥⇧⌘X",
      spoken: "Control Option Shift Command X",
    });
    expect(chordLabel("Shift+Alt+Ctrl+x", false).shown).toBe("Ctrl+Alt+Shift+X");
  });

  it("draws a named key as its symbol on Apple's platforms and its name elsewhere", () => {
    expect(chordLabel("ctrl+shift+enter", true)).toEqual({
      shown: "⌃⇧↵",
      spoken: "Control Shift Return",
    });
    expect(chordLabel("escape", false)).toEqual({ shown: "Esc", spoken: "Escape" });
    expect(chordLabel("arrowdown", false)).toEqual({ shown: "↓", spoken: "Down arrow" });
    expect(chordLabel("ctrl+`", false)).toEqual({ shown: "Ctrl+`", spoken: "Control Backtick" });
  });

  it("draws a function key and a character as themselves", () => {
    expect(chordLabel("f12", false).shown).toBe("F12");
    expect(chordLabel("meta+.", true)).toEqual({ shown: "⌘.", spoken: "Command ." });
  });

  it("draws every key a key map accepts", () => {
    for (const key of [...NAMED_KEYS, "space"]) {
      expect(() => chordLabel(key, false)).not.toThrow();
    }
  });

  it("draws every chord the daemon serves as a key to see and words to hear", () => {
    const drawn = chordCases()
      .map(({ app }) => app)
      .filter((app) => app !== null)
      .flatMap((app) => [true, false].map((apple) => ({ app, apple, ...chordLabel(app, apple) })));
    expect(drawn.filter(({ shown }) => /\s$/.test(shown))).toEqual([]);
    expect(drawn.filter(({ spoken }) => /(^|\s)(\s|$)/.test(spoken))).toEqual([]);
  });

  it("draws mod beside Option or Alt", () => {
    expect(chordLabel("alt+mod+b", true)).toEqual({ shown: "⌥⌘B", spoken: "Option Command B" });
    expect(chordLabel("alt+mod+b", false).shown).toBe("Ctrl+Alt+Shift+B");
  });

  it("refuses a modifier or a key it doesn't know rather than drawing it as written", () => {
    for (const chord of ["cmd+k", "mod+enterr", "mod+", "f25", "constructor"]) {
      expect(() => chordLabel(chord, false)).toThrow(`"${chord}" isn't a chord an app key takes`);
    }
  });

  it("refuses every chord the daemon refuses for an app, mod beside its own keys among them", () => {
    const refused = chordCases().filter(({ app }) => app === null);
    expect(refused.map(({ chord }) => chord)).toContain("shift+Mod+T");
    for (const { chord } of refused) {
      for (const apple of [true, false]) {
        expect(() => chordLabel(chord, apple)).toThrow(`"${chord}" isn't a chord an app key takes`);
      }
    }
  });
});
