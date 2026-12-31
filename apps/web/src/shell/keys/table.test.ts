import { describe, expect, it } from "vitest";
import { canonical, chordKeys } from "@bazhen/web-ui/keys.ts";
import { browserKeeps } from "./browser.ts";
import {
  APP_KEY_TABLE,
  chordFor,
  DEFAULT_BINDINGS,
  defaultBindings,
  PROJECT_PLACES,
} from "./table.ts";

const chords = APP_KEY_TABLE.flatMap((row) => row.chords.map((chord) => ({ row, chord })));

const kept = (apple: boolean) =>
  chords.filter(({ chord }) => browserKeeps(chord, apple)).map(({ chord }) => chord);

/** The presses the desktop window binds more than once. */
const pressedTwice = (apple: boolean) => {
  const keys = defaultBindings(apple, true).flatMap((row) =>
    row.chords.map((chord) => chordKeys(String(canonical(chord, "app")), apple)),
  );
  return keys.filter((k, i) => keys.indexOf(k) !== i);
};

const projectKeys = (apple: boolean, desktop: boolean) =>
  PROJECT_PLACES.map(
    (place) => defaultBindings(apple, desktop).find((b) => b.action === `project.${place}`)?.chords,
  );

const stepKeys = (apple: boolean) =>
  ["back", "forward", "shell.previous", "shell.next"].map(
    (action) => defaultBindings(apple, true).find((b) => b.action === action)?.chords,
  );

describe("the app keys table", () => {
  it("writes every default as an app's key map takes it, so none is Mod with Shift", () => {
    expect(chords.filter(({ chord }) => canonical(chord, "app") === null)).toEqual([]);
  });

  it("steps through the pages on a browser's keys, and through the shells on none", () => {
    expect([stepKeys(true), stepKeys(false)]).toEqual([
      [["mod+["], ["mod+]"], [], []],
      [["mod+["], ["mod+]"], [], []],
    ]);
  });

  it("warns only of a key that is one of its action's defaults", () => {
    const strays = APP_KEY_TABLE.flatMap(({ chords: own, caveats = [] }) =>
      caveats.filter(({ chord }) => !own.includes(chord)),
    );
    expect(strays).toEqual([]);
  });

  it("gives no two actions the same keys, on a Mac or elsewhere, in a tab or the desktop window", () => {
    expect([pressedTwice(true), pressedTwice(false)]).toEqual([[], []]);
  });

  it("binds no default to a chord a browser keeps for its tabs, on a Mac or elsewhere", () => {
    expect([kept(true), kept(false)]).toEqual([[], []]);
  });

  it("keeps for the desktop window only what a browser would take, and the search it has itself", () => {
    const alone = APP_KEY_TABLE.flatMap(({ desktopChords = [] }) => desktopChords);
    const reaches = (apple: boolean) => alone.filter((chord) => !browserKeeps(chord, apple));
    expect([alone, reaches(true), reaches(false)]).toEqual([
      ["mod+n", "mod+t", "mod+w", "mod+f"],
      ["mod+f"],
      ["mod+f"],
    ]);
  });

  it("switches projects on Alt and the digit in the desktop window off Apple alone", () => {
    const old = PROJECT_PLACES.map((place) => [`mod+${place}`]);
    expect([
      projectKeys(false, true),
      projectKeys(true, true),
      projectKeys(true, false),
      projectKeys(false, false),
    ]).toEqual([PROJECT_PLACES.map((place) => [`alt+${place}`, `mod+${place}`]), old, old, old]);
  });

  it("shows all projects on the digit before the first project's, and on no key on Apple's", () => {
    const keys = [false, true].flatMap((apple) =>
      [true, false].map(
        (desktop) =>
          defaultBindings(apple, desktop).find((b) => b.action === "project.all")?.chords,
      ),
    );
    expect(keys).toEqual([["alt+0", "mod+0"], ["mod+0"], [], []]);
  });

  it("opens Go to on Alt+K in the desktop window off Apple alone, first, so its button shows it", () => {
    const keys = [false, true].flatMap((apple) =>
      [true, false].map(
        (desktop) => defaultBindings(apple, desktop).find((b) => b.action === "goto")?.chords,
      ),
    );
    expect(keys).toEqual([["alt+k", "mod+k"], ["mod+k"], ["mod+k"], ["mod+k"]]);
  });

  it("opens Settings on Mod and the comma, in a tab and the desktop window", () => {
    const keys = [true, false].flatMap((apple) =>
      [true, false].map((desktop) => chordFor("settings", defaultBindings(apple, desktop))),
    );
    expect(keys).toEqual(["mod+,", "mod+,", "mod+,", "mod+,"]);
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
