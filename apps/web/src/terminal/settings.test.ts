import { describe, expect, it } from "vitest";
import { NO_CHANGES } from "./keymap.ts";
import { BUILT_IN, SETTINGS_KEYS, loadSettings } from "./settings.ts";

/** The settings of a device that stored `entries`. */
const load = (entries: Record<string, string>) =>
  loadSettings({ read: (key) => entries[key] ?? null });

const notAName = (entry: string) =>
  `${entry} is not a family name; put a name in quotes, as "Iosevka Term"`;

describe("a device's terminal settings", () => {
  it("are the built-in ones on a device that stored nothing, with no theme chosen", () => {
    expect(load({})).toEqual({
      keys: NO_CHANGES,
      terminal: BUILT_IN,
      startTheme: null,
      problems: [],
    });
  });

  it("are read from the keys the old app kept them under", () => {
    const { keys, terminal, startTheme, problems } = load({
      "bazhen.keyMap": '{"ctrl+enter":"\\n"}',
      "bazhen.optionIsMeta": "true",
      "bazhen.fontFamily": "Iosevka",
      "bazhen.fontSize": "16",
      "bazhen.terminalTheme": "light",
    });
    expect([
      keys.get("ctrl+enter"),
      terminal.optionIsMeta,
      terminal.fontFamily,
      terminal.fontSize,
      startTheme,
      problems,
    ]).toEqual(["\n", true, '"Iosevka"', 16, "light", []]);
  });

  it("hold the device's own keys alone, those it unbinds as null", () => {
    const { keys } = load({ [SETTINGS_KEYS.keyMap]: '{"meta+.":null,"Ctrl+j":"x"}' });
    expect([...keys]).toEqual([
      ["meta+.", null],
      ["ctrl+j", "x"],
    ]);
  });

  it.each([
    ["{shift+enter: 1}", "not JSON: line 1 needs a key in double quotes"],
    ["null", "not an object of chord to text"],
    ["[]", "not an object of chord to text"],
    ['{"hyper+enter":"x"}', 'unknown chord "hyper+enter"'],
    ['{"ctrl+j":13}', '"ctrl+j" must map to a string, or null to unbind it'],
  ])("change no key, naming the setting and why, for a stored map %j", (value, why) => {
    const { keys, problems } = load({ [SETTINGS_KEYS.keyMap]: value });
    expect([[...keys], problems]).toEqual([[], [`bazhen.keyMap: ${why}`]]);
  });

  it.each([
    ['  "Iosevka Term", monospace ', '"Iosevka Term", monospace'],
    ["Iosevka Term, Monospace", '"Iosevka Term", monospace'],
    ["'Fira Code',ui-monospace", '"Fira Code", ui-monospace'],
    ['"  Two  Spaces  "', '"Two  Spaces"'],
    ['"monospace"', '"monospace"'],
    ["inherit", '"inherit"'],
    ["-Mono_2, 等宽", '"-Mono_2", "等宽"'],
    ["a".repeat(200), `"${"a".repeat(200)}"`],
  ])("apply a stored family list, each name quoted unless it is generic: %j", (value, family) => {
    const { terminal, problems } = load({ [SETTINGS_KEYS.fontFamily]: value });
    expect([terminal.fontFamily, problems]).toEqual([family, []]);
  });

  it.each([
    ["", "empty"],
    ["   ", "empty"],
    ["a".repeat(201), "longer than 200 characters"],
    ["Iosevka /*", "contains a comment"],
    ['"Iosevka */"', "contains a comment"],
    ["Iosevka,", "an empty name between its commas"],
    ["Iosevka,, monospace", "an empty name between its commas"],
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
  ])("draw the bundled font alone, saying why, for a stored family %j", (value, why) => {
    const { terminal, problems } = load({ [SETTINGS_KEYS.fontFamily]: value });
    expect([terminal.fontFamily, problems]).toEqual([null, [`bazhen.fontFamily: ${why}`]]);
  });

  it.each([
    ["10", 10],
    ["13", 13],
    ["20", 20],
  ])("take a text size from the smallest to the largest: %j", (value, size) => {
    const { terminal, problems } = load({ [SETTINGS_KEYS.fontSize]: value });
    expect([terminal.fontSize, problems]).toEqual([size, []]);
  });

  it.each(["9", "21", "13.5", "1e1", "-12", "14px", "", " "])(
    "draw text in the device's default size, saying why, for a stored size %j",
    (value) => {
      const { terminal, problems } = load({ [SETTINGS_KEYS.fontSize]: value });
      expect([terminal.fontSize, problems]).toEqual([
        null,
        [`bazhen.fontSize: ${JSON.stringify(value)} is not a whole number from 10 to 20`],
      ]);
    },
  );

  it("choose no theme, saying why, for a stored one that is neither light nor dark", () => {
    const { startTheme, problems } = load({ [SETTINGS_KEYS.terminalTheme]: "solarized" });
    expect([startTheme, problems]).toEqual([
      null,
      ['bazhen.terminalTheme: "solarized" is not light or dark'],
    ]);
  });

  it("cut a long stored value short where a problem repeats it", () => {
    const long = "w".repeat(41);
    const cut = `${"w".repeat(39)}…`;
    const { problems } = load({
      [SETTINGS_KEYS.keyMap]: JSON.stringify({ [long]: "x" }),
      [SETTINGS_KEYS.fontFamily]: `${"(".repeat(41)}, Iosevka`,
      [SETTINGS_KEYS.terminalTheme]: long,
    });
    expect(problems).toEqual([
      `bazhen.keyMap: unknown chord "${cut}"`,
      `bazhen.fontFamily: ${notAName(`${"(".repeat(39)}…`)}`,
      `bazhen.terminalTheme: "${cut}" is not light or dark`,
    ]);
  });

  it("name every value that can't be used, and still apply the one that can", () => {
    const { terminal, problems } = load({
      [SETTINGS_KEYS.keyMap]: "x",
      [SETTINGS_KEYS.fontFamily]: "",
      [SETTINGS_KEYS.optionIsMeta]: "true",
    });
    expect([terminal.optionIsMeta, problems]).toEqual([
      true,
      ["bazhen.keyMap: not JSON: line 1 needs a { to start with", "bazhen.fontFamily: empty"],
    ]);
  });
});
