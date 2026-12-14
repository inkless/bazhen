import { describe, expect, test } from "vitest";
import { terminalColours, themeColours } from "./token-values.ts";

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
