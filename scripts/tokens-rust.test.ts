import { describe, expect, it } from "vitest";
import { holderColours } from "./tokens-rust.ts";

const colour = (hex: string) => ({ l: 0, c: 0, h: 0, hex });

describe("holderColours", () => {
  it("writes each terminal set's text and background as a const named for the set", () => {
    const rust = holderColours({
      light: { "color-terminal-text": colour("#15171a"), "color-terminal-bg": colour("#fcfcfa") },
      dark: { "color-terminal-text": colour("#d7dfda"), "color-terminal-bg": colour("#0d1110") },
    });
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
    expect(rust.endsWith("};\n")).toBe(true);
  });

  it("refuses a set with no background, rather than telling a program nothing", () => {
    expect(() => holderColours({ dark: { "color-terminal-text": colour("#d7dfda") } })).toThrow(
      "the dark terminal set has no color-terminal-bg",
    );
  });
});
