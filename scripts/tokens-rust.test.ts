import { describe, expect, it } from "vitest";
import { daemonPalettes, holderColours, protocolColours } from "./tokens-rust.ts";

const colour = (hex: string) => ({ l: 0, c: 0, h: 0, hex });
const NAMES = ["black", "red", "green", "yellow", "blue", "magenta", "cyan", "white"];

/** A terminal set whose colours are `text`, `background` and sixteen that count up from `first`. */
const set = (text: string, background: string, first = 0) => ({
  "color-terminal-text": colour(text),
  "color-terminal-bg": colour(background),
  ...Object.fromEntries(
    ["", "bright-"].flatMap((bright, row) =>
      NAMES.map((name, i) => [
        `color-terminal-ansi-${bright}${name}`,
        colour(`#0000${(first + row * 8 + i).toString(16).padStart(2, "0")}`),
      ]),
    ),
  ),
});
const SETS = {
  light: set("#15171a", "#fcfcfa"),
  dark: set("#d7dfda", "#0d1110"),
  "rose-pine-light": set("#111111", "#eeeeee"),
  "rose-pine-dark": set("#e0def4", "#191724", 0x20),
};

describe("holderColours", () => {
  it("writes the first theme's text and background as a const for each set, and no other's", () => {
    const rust = holderColours(SETS);
    expect(rust).toContain(
      [
        "pub(crate) const LIGHT: ThemeColours = ThemeColours {",
        "    text: [0x15, 0x17, 0x1a],",
        "    background: [0xfc, 0xfc, 0xfa],",
        "};",
        "",
        "pub(crate) const DARK: ThemeColours = ThemeColours {",
        "    text: [0xd7, 0xdf, 0xda],",
        "    background: [0x0d, 0x11, 0x10],",
        "};",
        "",
      ].join("\n"),
    );
    expect(rust.match(/const /g)).toHaveLength(2);
    expect(rust.endsWith("};\n")).toBe(true);
  });

  it("refuses a set with no background, rather than telling a program nothing", () => {
    const { "color-terminal-bg": _, ...dark } = SETS.dark;
    expect(() => holderColours({ ...SETS, dark })).toThrow(
      "the dark terminal set has no color-terminal-bg",
    );
  });
});

describe("daemonPalettes", () => {
  const rust = daemonPalettes(["bazhen", "rose-pine"], SETS);

  it("gives each theme's light and dark its own text, background and sixteen colours", () => {
    expect(rust).toContain(
      "        (Colours::RosePine, TuiTheme::Dark) => ROSE_PINE_DARK,\n    }\n",
    );
    const dark = rust.slice(rust.indexOf("const ROSE_PINE_DARK: Palette = Palette {"));
    expect(dark).toContain(
      "    text: Rgb(0xe0, 0xde, 0xf4),\n    background: Rgb(0x19, 0x17, 0x24),\n",
    );
    const own = [...dark.matchAll(/^ {8}Rgb\(0x00, 0x00, 0x([0-9a-f]{2})\),$/gm)].map(([, b]) => b);
    expect(own).toEqual(Array.from({ length: 16 }, (_, i) => (0x20 + i).toString(16)));
  });

  it("refuses a set without one of the sixteen", () => {
    const dark = Object.fromEntries(
      Object.entries(SETS["rose-pine-dark"]).filter(([name]) => !name.endsWith("bright-cyan")),
    );
    expect(() =>
      daemonPalettes(["bazhen", "rose-pine"], { ...SETS, "rose-pine-dark": dark }),
    ).toThrow("the rose-pine-dark terminal set has no color-terminal-ansi-bright-cyan");
  });
});

describe("protocolColours", () => {
  it("names each theme as a variant and as the wire spells it, the first the default", () => {
    const rust = protocolColours(["bazhen", "rose-pine"]);
    expect(rust).toContain("pub enum Colours {\n    #[default]\n    Bazhen,\n    RosePine,\n}\n");
    expect(rust).toContain('            Self::RosePine => "rose-pine",\n');
    expect(rust).toContain("pub const ALL: [Self; 2] = [Self::Bazhen, Self::RosePine];");
  });
});
