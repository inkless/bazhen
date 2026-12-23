import { describe, expect, it } from "vitest";
import { APPLE_KEY_MAP, DEFAULT_KEY_MAP } from "./keymap.ts";
import { BUILT_IN, SETTINGS_KEYS, loadSettings } from "./settings.ts";

/** The settings of a device that stored `entries`, over the default key map. */
const load = (entries: Record<string, string>, keyMap = DEFAULT_KEY_MAP) =>
  loadSettings({ read: (key) => entries[key] ?? null }, keyMap);

const notAName = (entry: string) =>
  `${entry} is not a family name; put a name in quotes, as "Iosevka Term"`;

describe("a device's terminal settings", () => {
  it("are the built-in ones on a device that stored nothing, with no theme chosen", () => {
    expect(load({})).toEqual({ terminal: BUILT_IN, startTheme: null, problems: [] });
  });

  it("are read from the keys the old app kept them under", () => {
    const { terminal, startTheme, problems } = load({
      "bazhen.keyMap": '{"ctrl+enter":"\\n"}',
      "bazhen.optionIsMeta": "true",
      "bazhen.fontFamily": "Iosevka",
      "bazhen.terminalTheme": "light",
    });
    expect([
      terminal.keyMap.get("ctrl+enter"),
      terminal.optionIsMeta,
      terminal.fontFamily,
      startTheme,
      problems,
    ]).toEqual(["\n", true, '"Iosevka"', "light", []]);
  });

  it("lay the device's keys over the map given, unbinding those bound to null", () => {
    const { keyMap } = load(
      { [SETTINGS_KEYS.keyMap]: '{"meta+.":null,"ctrl+j":"x"}' },
      APPLE_KEY_MAP,
    ).terminal;
    expect([...keyMap]).toEqual([
      ["shift+enter", "\x1b\r"],
      ["ctrl+j", "x"],
    ]);
  });

  it.each([
    ["{shift+enter: 1}", "not JSON"],
    ["null", "not an object of chord to text"],
    ["[]", "not an object of chord to text"],
    ['{"hyper+enter":"x"}', 'unknown chord "hyper+enter"'],
    ['{"ctrl+j":13}', '"ctrl+j" must map to a string, or null to unbind it'],
  ])("keep the map given, naming the key and why, for a stored map %j", (value, why) => {
    const { terminal, problems } = load({ [SETTINGS_KEYS.keyMap]: value }, APPLE_KEY_MAP);
    expect([terminal.keyMap, problems]).toEqual([APPLE_KEY_MAP, [`bazhen.keyMap: ${why}`]]);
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
      ["bazhen.keyMap: not JSON", "bazhen.fontFamily: empty"],
    ]);
  });
});
