import type { AppKey, KeysProblem, KeysResponse, TuiTheme } from "@bazhen/protocol/web";
import { describe, expect, it } from "vitest";
import type { launchAgent, openShell, relaunchAgent, respawnAgent } from "../api.ts";
import { DEFAULT_KEY_MAP } from "./keymap.ts";
import { loadSettings, newTerminalTheme, SETTINGS_KEYS, type StartTheme } from "./settings.ts";

const storage = (entries: Record<string, string>) => ({
  read: (key: string) => entries[key] ?? null,
});

const notAName = (entry: string) =>
  `${entry} is not a family name; put a name in quotes, as "Iosevka Term"`;

const daemon = (
  terminal: KeysResponse["terminal"],
  problems: KeysProblem[] = [],
  app: AppKey[] = [],
): KeysResponse => ({ app, terminal, problems });

describe("keys.toml under a device's own key map", () => {
  it("puts the daemon's chords over the defaults, and the device's over the daemon's", () => {
    const shared = daemon([
      { chord: "ctrl+a", text: "from the daemon" },
      { chord: "ctrl+b", text: "from the daemon" },
    ]);
    const settings = loadSettings(
      storage({ [SETTINGS_KEYS.keyMap]: '{"ctrl+b":"from the device"}' }),
      false,
      shared,
    );
    expect([
      settings.keyMap.get("shift+enter"),
      settings.keyMap.get("ctrl+a"),
      settings.keyMap.get("ctrl+b"),
    ]).toEqual(["\x1b\r", "from the daemon", "from the device"]);
    // Control: with no device map, the daemon's own text for ctrl+b stands.
    expect(loadSettings(storage({}), false, shared).keyMap.get("ctrl+b")).toBe("from the daemon");
  });

  it("unbinds at the daemon's layer, and lets the device bind the chord again", () => {
    const shared = daemon([{ chord: "shift+enter", text: null }]);
    expect(loadSettings(storage({}), false, shared).keyMap.has("shift+enter")).toBe(false);
    const again = loadSettings(
      storage({ [SETTINGS_KEYS.keyMap]: '{"shift+enter":"\\n"}' }),
      false,
      shared,
    );
    expect(again.keyMap.get("shift+enter")).toBe("\n");
  });

  it("keeps the daemon's keys under a device map that isn't usable", () => {
    const settings = loadSettings(
      storage({ [SETTINGS_KEYS.keyMap]: "[]" }),
      false,
      daemon([{ chord: "ctrl+a", text: "x" }]),
    );
    expect(settings.keyMap.get("ctrl+a")).toBe("x");
    expect(settings.problem).toContain("Your key map was not applied");
  });

  it("is the defaults alone while the daemon's keys are unread", () => {
    expect(loadSettings(storage({}), false, null).keyMap).toEqual(DEFAULT_KEY_MAP);
  });

  it("says which of keys.toml wasn't applied, the daemon's word then the app's on its actions", () => {
    const settings = loadSettings(
      storage({}),
      false,
      daemon(
        [{ chord: "ctrl+a", text: "x" }],
        [{ key: 'terminal."cmd+a"', problem: '"cmd" isn\'t a modifier' }],
        [
          { action: "gotoo", chords: ["mod+k"] },
          { action: "goto", chords: ["mod+j"] },
        ],
      ),
    );
    expect(settings.problem).toBe(
      'Some of keys.toml was not applied: terminal."cmd+a": "cmd" isn\'t a modifier; app.gotoo: there is no such action.',
    );
    expect(settings.keyMap.get("ctrl+a")).toBe("x");
  });

  it("says which of keys.toml's app keys the browser keeps for its tabs, as this platform has them", () => {
    const keys = daemon([], [], [{ action: "shell.new", chords: ["mod+t", "mod+\\"] }]);
    const said =
      'Some of keys.toml won\'t always fire: app."shell.new": the browser keeps mod+t for its tabs, so the page never sees it.';
    expect([
      loadSettings(storage({}), false, keys).problem,
      loadSettings(storage({}), true, keys).problem,
    ]).toEqual([said, said]);
    const macOnly = daemon([], [], [{ action: "shell.new", chords: ["meta+shift+t"] }]);
    expect(loadSettings(storage({}), false, macOnly).problem).toBeNull();
  });

  it("says which of keys.toml's terminal keys an app key takes first, always or at times", () => {
    const keys = daemon([
      { chord: "ctrl+shift+i", text: "a" },
      { chord: "ctrl+shift+:", text: "b" },
      { chord: "ctrl+shift+u", text: "c" },
      { chord: "?", text: "d" },
      { chord: "ctrl+shift+o", text: null },
    ]);
    expect(loadSettings(storage({}), false, keys).problem).toBe(
      'Some of keys.toml won\'t always fire: terminal."ctrl+shift+i": the app\'s Needs you key takes it first, so the terminal never sees it; terminal."ctrl+shift+:": the app\'s Back to the last agent key takes it first once another agent has been shown, so the terminal may not see it.',
    );
    expect(loadSettings(storage({}), true, keys).problem).toBeNull();
  });

  it("says nothing of keys.toml when all of it applied", () => {
    const settings = loadSettings(
      storage({}),
      false,
      daemon([{ chord: "ctrl+a", text: "x" }], [], [{ action: "goto", chords: ["mod+j"] }]),
    );
    expect(settings.problem).toBeNull();
  });
});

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
