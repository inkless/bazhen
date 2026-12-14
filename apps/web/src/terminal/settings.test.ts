import type { TuiTheme } from "@bazhen/protocol/web";
import { describe, expect, it } from "vitest";
import type { launchAgent, openShell, relaunchAgent, respawnAgent } from "../api.ts";
import { DEFAULT_KEY_MAP } from "./keymap.ts";
import { loadSettings, newTerminalTheme, SETTINGS_KEYS, type StartTheme } from "./settings.ts";

const storage = (entries: Record<string, string>) => ({
  read: (key: string) => entries[key] ?? null,
});

const notAName = (entry: string) =>
  `${entry} is not a family name; put a name in quotes, as "Iosevka Term"`;

describe("a device's terminal settings", () => {
  it("keeps the defaults on a device that stored nothing: Shift+Enter, and Option typing characters", () => {
    expect(loadSettings(storage({}))).toEqual({
      keyMap: DEFAULT_KEY_MAP,
      optionIsMeta: false,
      fontFamily: null,
      problem: null,
    });
  });

  it("applies a stored key map, and Option as Meta when asked", () => {
    const settings = loadSettings(
      storage({
        [SETTINGS_KEYS.keyMap]: '{"ctrl+enter":"\\n"}',
        [SETTINGS_KEYS.optionIsMeta]: "true",
      }),
    );
    expect([settings.keyMap.get("ctrl+enter"), settings.optionIsMeta]).toEqual(["\n", true]);
  });

  it("adds Apple's defaults on an Apple device, under the user's own map", () => {
    expect(loadSettings(storage({}), true).keyMap.get("meta+.")).toBe("\x1b");
    const unbound = loadSettings(storage({ [SETTINGS_KEYS.keyMap]: '{"meta+.":null}' }), true);
    expect(unbound.keyMap.has("meta+.")).toBe(false);
  });

  it("keeps the defaults and says why when the stored key map isn't usable", () => {
    const settings = loadSettings(storage({ [SETTINGS_KEYS.keyMap]: "not a map" }));
    expect([settings.keyMap, settings.problem]).toEqual([
      DEFAULT_KEY_MAP,
      "Your key map was not applied: a key map is an object of chord to text.",
    ]);
  });

  it.each([
    ['  "Iosevka Term", monospace ', '"Iosevka Term", monospace'],
    ["Iosevka Term, Monospace", '"Iosevka Term", monospace'],
    ["'Fira Code',ui-monospace", '"Fira Code", ui-monospace'],
    ['"  Two  Spaces  "', '"Two  Spaces"'],
    ['"monospace"', '"monospace"'],
    ["inherit", '"inherit"'],
    ["-Mono_2, 等宽", '"-Mono_2", "等宽"'],
  ])("applies a stored family list, each name quoted unless it is generic: %j", (value, family) => {
    expect(loadSettings(storage({ [SETTINGS_KEYS.fontFamily]: value }))).toMatchObject({
      fontFamily: family,
      problem: null,
    });
  });

  it.each([
    ["", "it is empty"],
    ["   ", "it is empty"],
    ["a".repeat(201), "it is longer than 200 characters"],
    ["Iosevka /*", "it may not contain a comment"],
    ['"Iosevka */"', "it may not contain a comment"],
    ["Iosevka,", "it has an empty name between its commas"],
    ["Iosevka,, monospace", "it has an empty name between its commas"],
    ['"Iosevka', notAName('"Iosevka')],
    ["'Iosevka\"", notAName("'Iosevka\"")],
    ["url(x)", notAName("url(x)")],
    ["1Mono", notAName("1Mono")],
    ["Iosevka -2", notAName("Iosevka -2")],
    ["Iosevka; color: red", notAName("Iosevka; color: red")],
    ['"Iosevka; color: red"', notAName('"Iosevka; color: red"')],
    ['"Iosevka}"', notAName('"Iosevka}"')],
    ['"Iose\\vka"', notAName('"Iose\\vka"')],
    ['"Iosevka\nTerm"', notAName('"Iosevka\nTerm"')],
    ['"</style>"', notAName('"</style>"')],
  ])("draws the bundled font and says why for a stored family it can't use: %j", (value, why) => {
    const settings = loadSettings(storage({ [SETTINGS_KEYS.fontFamily]: value }));
    expect([settings.fontFamily, settings.problem]).toEqual([
      null,
      `Your terminal font was not applied: ${why}.`,
    ]);
  });

  it("takes a family of exactly 200 characters", () => {
    const family = "a".repeat(200);
    expect(loadSettings(storage({ [SETTINGS_KEYS.fontFamily]: family })).fontFamily).toBe(
      `"${family}"`,
    );
  });

  it("says what is wrong with both the key map and the font when neither is usable", () => {
    const settings = loadSettings(
      storage({ [SETTINGS_KEYS.keyMap]: "not a map", [SETTINGS_KEYS.fontFamily]: "" }),
    );
    expect(settings.problem).toBe(
      "Your key map was not applied: a key map is an object of chord to text. " +
        "Your terminal font was not applied: it is empty.",
    );
  });

  it("starts new terminals dark on a device that stored no terminal theme", () => {
    expect(newTerminalTheme(storage({}))).toBe("dark");
  });

  it("starts new terminals in a stored light, which only the setting can name", () => {
    expect(newTerminalTheme(storage({ [SETTINGS_KEYS.terminalTheme]: "light" }))).toBe("light");
  });

  it("starts dark and says why when the stored terminal theme isn't one", () => {
    const stored = storage({ [SETTINGS_KEYS.terminalTheme]: "solarized" });
    expect(newTerminalTheme(stored)).toBe("dark");
    expect(loadSettings(stored).problem).toBe(
      'Your terminal theme was not applied: "solarized" is not light or dark.',
    );
  });
});

/** Whether a call whose theme is `P` takes `T`, decided by `make typecheck`. */
type Takes<T, P> = [T] extends [P] ? true : false;

/** Whether each call that starts a terminal takes `T` as its theme, one answer per call. */
interface StartsIn<T> {
  launch: Takes<T, Parameters<typeof launchAgent>[2]>;
  shell: Takes<T, Parameters<typeof openShell>[1]>;
  respawn: Takes<T, Parameters<typeof respawnAgent>[2]>;
  relaunch: Takes<T, Parameters<typeof relaunchAgent>[2]>;
}

describe("the theme a terminal starts in", () => {
  it("is the device's setting, never a bare theme such as the page's scheme", () => {
    // Each value is a type error if its call takes another: `pageTheme().scheme()` is a TuiTheme.
    const setting: StartsIn<StartTheme> = {
      launch: true,
      shell: true,
      respawn: true,
      relaunch: true,
    };
    const scheme: StartsIn<TuiTheme> = {
      launch: false,
      shell: false,
      respawn: false,
      relaunch: false,
    };
    expect([setting, scheme].map((calls) => Object.values(calls))).toEqual([
      [true, true, true, true],
      [false, false, false, false],
    ]);
    // With nothing stored, the setting a call is given is dark, whatever the page's scheme.
    expect(newTerminalTheme(storage({}))).toBe("dark");
  });
});
