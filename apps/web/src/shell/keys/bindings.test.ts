import { describe, expect, it } from "vitest";
import { bindingsFrom, NOTHING_SERVED, PROBLEMS_SHOWN } from "./bindings.ts";
import { matchAppKey } from "./match.ts";
import { chordFor, DEFAULT_BINDINGS, defaultBindings } from "./table.ts";

const MAC = true;
const LINUX = false;

/** The bindings with `app` in config.toml, as each action's chords. */
const bound = (app: Record<string, string[]>, apple = LINUX, desktop = false) =>
  bindingsFrom(
    { ...NOTHING_SERVED, app: Object.entries(app).map(([id, chords]) => ({ id, chords })) },
    apple,
    desktop,
  );

const problem = (n: number) => ({ id: String(n), key: `app.K${n}`, problem: "no" });

/** The keys `action` has with `app` in config.toml. */
const keysOf = (action: string, app: Record<string, string[]>, apple = LINUX, desktop = false) =>
  bound(app, apple, desktop).keys.find((b) => b.action === action)?.chords;

/** The keys the shortcut list keeps when config.toml gives `chord` to Go to. */
const shortcutsUnder = (chord: string, apple: boolean) =>
  keysOf("shortcuts", { goto: [chord] }, apple);

describe("bindingsFrom", () => {
  it("keeps every default when config.toml sets nothing", () => {
    expect(bindingsFrom(NOTHING_SERVED, LINUX, false)).toEqual({
      keys: DEFAULT_BINDINGS,
      problems: [],
      problemCount: 0,
    });
  });

  it("gives the desktop window the keys a browser keeps, under config.toml's as any default", () => {
    const keys = (app: Record<string, string[]>) =>
      ["agent.start", "shell.new", "shell.close"].map(
        (action) => bound(app, LINUX, true).keys.find((b) => b.action === action)?.chords,
      );
    expect([bound({}, LINUX, true).keys, keys({}), keys({ goto: ["mod+w"] })]).toEqual([
      defaultBindings(LINUX, true),
      [["mod+n"], ["mod+t", "mod+\\"], ["mod+w"]],
      [["mod+n"], ["mod+t", "mod+\\"], []],
    ]);
  });

  it("gives an action config.toml binds exactly its keys there, and leaves the others theirs", () => {
    const app = { goto: ["mod+j", "mod+p"] };
    expect([keysOf("goto", app), keysOf("needs-you", app)]).toEqual([
      ["mod+j", "mod+p"],
      ["mod+i"],
    ]);
  });

  it("gives Go to only config.toml's keys in the desktop window, and Alt+K to what it binds there", () => {
    const files = [{}, { goto: ["mod+j"] }, { "agent.pin": ["alt+k"] }];
    expect(files.map((app) => keysOf("goto", app, LINUX, true))).toEqual([
      ["alt+k", "mod+k"],
      ["mod+j"],
      ["mod+k"],
    ]);
  });

  it("has no key for the steps through the shells but config.toml's, which works in the desktop window", () => {
    const app = { "shell.previous": ["mod+alt+arrowleft"], "shell.next": ["mod+alt+arrowright"] };
    const stepped = (apple: boolean) =>
      ["ArrowLeft", "ArrowRight"].map((key) => {
        const held = { ctrlKey: !apple, shiftKey: !apple, altKey: true, metaKey: apple };
        const pressed = {
          type: "keydown",
          key,
          code: key,
          isComposing: false,
          keyCode: 0,
          ...held,
        };
        return matchAppKey(pressed, bound(app, apple, true).keys, apple, true);
      });
    expect([keysOf("shell.previous", {}), keysOf("shell.next", {})]).toEqual([[], []]);
    expect([stepped(LINUX), stepped(MAC)]).toEqual([Object.keys(app), Object.keys(app)]);
  });

  it("leaves an action config.toml unbinds with no key", () => {
    const { keys } = bound({ "fleet.toggle": [] });
    expect([keys.length, chordFor("fleet.toggle", keys)]).toEqual([
      DEFAULT_BINDINGS.length,
      undefined,
    ]);
  });

  it("takes a default another action's key in config.toml meets, and only that one", () => {
    const app = { goto: ["mod+b"], "needs-you": ["?"] };
    expect([keysOf("fleet.toggle", app), keysOf("shortcuts", app)]).toEqual([[], ["mod+/"]]);
  });

  it("knows a press written another way for the platform it is on", () => {
    expect([
      shortcutsUnder("ctrl+shift+?", LINUX),
      shortcutsUnder("ctrl+shift+/", LINUX),
      shortcutsUnder("ctrl+shift+/", MAC),
      shortcutsUnder("meta+/", MAC),
      shortcutsUnder("shift+?", LINUX),
    ]).toEqual([["?"], ["?"], ["mod+/", "?"], ["?"], ["mod+/"]]);
  });

  it("puts the person's keys before the defaults, so theirs is the one a press finds", () => {
    expect(bound({ "details.toggle": ["mod+j"] }).keys[0]?.action).toBe("details.toggle");
  });

  it("makes an action the app hasn't a problem, named as config.toml writes it, and frees its key", () => {
    const app = { "shell.rename": ["mod+k"], zoom: ["mod+i"] };
    const { problems, problemCount } = bound(app);
    expect([problems.map(({ key, problem: why }) => [key, why]), problemCount]).toEqual([
      [
        ['keys.app."shell.rename"', "this app has no such action"],
        ["keys.app.zoom", "this app has no such action"],
      ],
      2,
    ]);
    expect(keysOf("goto", app)).toEqual(["mod+k"]);
  });

  it("shows the first problems, each under an id of its own, and counts the rest", () => {
    const { problems, problemCount } = bindingsFrom(
      {
        ...NOTHING_SERVED,
        app: ["a", "b"].map((id) => ({ id, chords: [] })),
        problems: Array.from({ length: PROBLEMS_SHOWN - 1 }, (_, n) => problem(n)),
        problemCount: 30,
      },
      LINUX,
      false,
    );
    expect([problems.length, new Set(problems.map((p) => p.id)).size, problemCount]).toEqual([
      PROBLEMS_SHOWN,
      PROBLEMS_SHOWN,
      32,
    ]);
    expect(problems.at(-1)?.key).toBe("keys.app.a");
  });

  it("leaves the count of problems unknown when it can't be read, whatever it finds itself", () => {
    const app = [{ id: "a", chords: [] }];
    const { problems, problemCount } = bindingsFrom(
      { ...NOTHING_SERVED, app, problemCount: null },
      LINUX,
      false,
    );
    expect([problems.length, problemCount]).toEqual([1, null]);
  });
});
