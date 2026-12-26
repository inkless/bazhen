import { describe, expect, it } from "vitest";
import { canonical, chordKeys } from "@bazhen/web-ui/keys.ts";
import { browserKeeps } from "./browser.ts";
import { APP_KEY_TABLE, chordFor, DEFAULT_BINDINGS, DESKTOP_BINDINGS } from "./table.ts";

const chords = APP_KEY_TABLE.flatMap((row) => row.chords.map((chord) => ({ row, chord })));

const kept = (apple: boolean) =>
  chords.filter(({ chord }) => browserKeeps(chord, apple)).map(({ chord }) => chord);

describe("the app keys table", () => {
  it("writes every default as an app's key map takes it, so none is Mod with Shift", () => {
    expect(chords.filter(({ chord }) => canonical(chord, "app") === null)).toEqual([]);
  });

  it("gives no two actions the same keys, on a Mac or elsewhere, in a tab or the desktop window", () => {
    const taken = DESKTOP_BINDINGS.flatMap((row) =>
      row.chords.map((chord) => String(canonical(chord, "app"))),
    );
    const twice = (apple: boolean) => {
      const keys = taken.map((chord) => chordKeys(chord, apple));
      return keys.filter((k, i) => keys.indexOf(k) !== i);
    };
    expect([twice(true), twice(false)]).toEqual([[], []]);
  });

  it("binds no default to a chord a browser keeps for its tabs, on a Mac or elsewhere", () => {
    expect([kept(true), kept(false)]).toEqual([[], []]);
  });

  it("keeps for the desktop window only what a browser would take, on a Mac and elsewhere", () => {
    const alone = APP_KEY_TABLE.flatMap(({ desktopChords = [] }) => desktopChords);
    const reaches = (apple: boolean) => alone.filter((chord) => !browserKeeps(chord, apple));
    expect([alone, reaches(true), reaches(false)]).toEqual([["mod+n", "mod+t", "mod+w"], [], []]);
  });

  it("shows an action's first key on its button, and none for an action without one", () => {
    expect(chordFor("shortcuts", DEFAULT_BINDINGS)).toBe("mod+/");
    expect(chordFor("fleet.toggle", [])).toBeUndefined();
    expect(
      chordFor("fleet.toggle", [{ action: "fleet.toggle", chords: ["mod+alt+f", "mod+b"] }]),
    ).toBe("mod+alt+f");
  });

  it("opens Go to on Mod+K, first in the Go group", () => {
    expect([
      chordFor("goto", DEFAULT_BINDINGS),
      APP_KEY_TABLE[0]?.action,
      APP_KEY_TABLE[0]?.group,
    ]).toEqual(["mod+k", "goto", "Go"]);
  });

  it("serves the table's keys in the daemon's shape, one entry an action", () => {
    expect(DEFAULT_BINDINGS.find((b) => b.action === "shortcuts")).toEqual({
      action: "shortcuts",
      chords: ["mod+/", "?"],
    });
    expect(DEFAULT_BINDINGS).toHaveLength(APP_KEY_TABLE.length);
  });
});
