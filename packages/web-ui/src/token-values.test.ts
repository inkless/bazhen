import { describe, expect, test } from "vitest";
import type { ThemeToken } from "./token-sheet.ts";
import { terminalColours } from "./terminal-values.ts";
import { themeColours } from "./token-values.ts";

describe("the generated token values", () => {
  test("hold each scheme's and contrast's app colours, under the same names", () => {
    const names = [...themeColours("light", false).keys()];
    expect(names).toContain("color-text");
    for (const scheme of ["light", "dark"] as const) {
      for (const more of [false, true]) {
        expect([...themeColours(scheme, more).keys()]).toEqual(names);
      }
    }
    expect(themeColours("light", false).get("color-bg")).not.toEqual(
      themeColours("dark", false).get("color-bg"),
    );
  });

  test("keep the terminal's colours apart from the app's, the same names in each set", () => {
    expect([...themeColours("dark", false).keys()].filter((n) => n.includes("terminal"))).toEqual(
      [],
    );
    expect([...terminalColours("dark").keys()]).toEqual([...terminalColours("light").keys()]);
    expect(terminalColours("dark").get("color-terminal-bg")?.hex).toMatch(/^#[0-9a-f]{6}$/);
  });
});

const TONES = ["neutral", "accent", "positive", "caution", "attention", "danger"] as const;

/** `hex` with each sRGB channel ×1.08, rounded and held at 255: the mockup's brightness(1.08). */
const brightened = (hex: string) =>
  `#${[1, 3, 5]
    .map((at) => Math.min(255, Math.round(Number.parseInt(hex.slice(at, at + 2), 16) * 1.08)))
    .map((channel) => channel.toString(16).padStart(2, "0"))
    .join("")}`;

describe("a solid fill's hover", () => {
  test("is the fill brightened ×1.08, in each scheme", () => {
    for (const scheme of ["light", "dark"] as const) {
      const colours = themeColours(scheme, false);
      const hex = (name: ThemeToken) => String(colours.get(name)?.hex);
      expect(TONES.map((tone) => hex(`color-tone-${tone}-solid-hover`))).toEqual(
        TONES.map((tone) => brightened(hex(`color-tone-${tone}-solid`))),
      );
    }
  });
});
