import { describe, expect, test } from "vitest";
import { Colours, TERMINAL_COLOURS } from "@bazhen/protocol/web";
import { terminalTheme } from "./theme.ts";

const COLOUR_KEYS = [
  "background",
  "foreground",
  "cursor",
  "cursorAccent",
  "selectionBackground",
  "selectionInactiveBackground",
  "selectionForeground",
  ...["black", "red", "green", "yellow", "blue", "magenta", "cyan", "white"].flatMap((n) => [
    n,
    `bright${n[0]?.toUpperCase()}${n.slice(1)}`,
  ]),
];

/** The red channel of `#rrggbb`, which is the grey for a neutral. */
const grey = (hex = "") => Number.parseInt(hex.slice(1, 3), 16);

describe("terminalTheme", () => {
  test("sets every colour xterm.js would otherwise take from its own dark default", () => {
    const theme = terminalTheme("light", "bazhen");
    for (const key of COLOUR_KEYS) expect(Reflect.get(theme, key)).toMatch(/^#[0-9a-f]{6}$/);
  });

  test("is dark text on a light background in light, and the reverse in dark", () => {
    const light = terminalTheme("light", "bazhen");
    const dark = terminalTheme("dark", "bazhen");
    expect(grey(light.background)).toBeGreaterThan(200);
    expect(grey(light.foreground)).toBeLessThan(80);
    expect(grey(dark.background)).toBeLessThan(40);
    expect(grey(dark.foreground)).toBeGreaterThan(200);
  });
});

describe("terminalTheme in other colours", () => {
  test("draws a terminal of either set in each theme's own, all of them", () => {
    const themes = Colours.options.flatMap((colours) =>
      (["light", "dark"] as const).map((set) => {
        const theme = terminalTheme(set, colours);
        for (const key of COLOUR_KEYS) expect(Reflect.get(theme, key)).toMatch(/^#[0-9a-f]{6}$/);
        return JSON.stringify(theme);
      }),
    );
    // Whole themes, as two may share a background.
    expect(new Set(themes).size).toBe(Colours.options.length * 2);
    expect(terminalTheme("dark", "gruvbox").background).toBe("#1d2021");
  });
});

describe("the colours the holder tells programs", () => {
  test("are each terminal set's text and background", () => {
    for (const scheme of ["light", "dark"] as const) {
      const theme = terminalTheme(scheme, "bazhen");
      expect({ text: theme.foreground, background: theme.background }).toEqual(
        TERMINAL_COLOURS[scheme],
      );
    }
  });
});
