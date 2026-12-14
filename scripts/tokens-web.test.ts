import { describe, expect, it } from "vitest";
import { load, type Json, type Source } from "./token-source.ts";
import {
  colours,
  css,
  cssValue,
  modeColourProblems,
  terminalProblems,
  terminalSchemeProblems,
  webProblems,
} from "./tokens-web.ts";

const colour = (l: number, hex: string, alpha?: number) => ({
  colorSpace: "oklch",
  components: [l, 0, 0],
  ...(alpha === undefined ? {} : { alpha }),
  hex,
});
const px = (value: number) => ({ value, unit: "px" });
const ref = (file: string) => [{ $ref: file }];

const LABEL = {
  fontFamily: "{font.family.mono}",
  fontSize: "{font.size.sm}",
  fontWeight: "{font.weight.bold}",
  letterSpacing: px(-0.1),
  lineHeight: 1.3,
};

const BASE = {
  color: {
    $type: "color",
    bg: { $value: "{color.white}" },
    text: { $root: { $value: "{color.black}" }, muted: { $value: "{color.grey}" } },
    border: { $value: "{color.grey}" },
  },
  size: { $type: "dimension", hit: { $value: px(24) } },
  font: {
    size: { $type: "dimension", sm: { $value: px(13.6) } },
    family: { $type: "fontFamily", mono: { $value: ["ui-monospace", "SF Mono", "monospace"] } },
    weight: { $type: "fontWeight", bold: { $value: 700 } },
  },
  typography: { $type: "typography", label: { $value: LABEL } },
  duration: { $type: "duration", fast: { $value: { value: 100, unit: "ms" } } },
  easing: { $type: "cubicBezier", standard: { $value: [0.2, 0, 0, 1] } },
  shadow: {
    $type: "shadow",
    overlay: {
      $value: {
        color: "{color.scrim}",
        offsetX: px(0),
        offsetY: px(8),
        blur: px(32),
        spread: px(0),
      },
    },
  },
};

/** A source with every modifier the web draws; each file overridable by name. */
function source(files: Record<string, Json> = {}, input?: Json): Source {
  return {
    resolver: {
      version: "2025.10",
      sets: {
        primitives: { sources: ref("primitives.json") },
        base: { sources: ref("base.json") },
      },
      modifiers: {
        theme: {
          contexts: {
            light: [],
            dark: ref("dark.json"),
            "light-more-contrast": ref("more-light.json"),
            "dark-more-contrast": [...ref("dark.json"), ...ref("more-dark.json")],
          },
          default: "light",
        },
        input: input ?? { contexts: { fine: [], coarse: ref("coarse.json") }, default: "fine" },
        motion: { contexts: { full: [], reduced: ref("reduced.json") }, default: "full" },
        terminal: {
          contexts: { light: ref("terminal-light.json"), dark: ref("terminal-dark.json") },
          default: "dark",
        },
      },
      resolutionOrder: [
        "#/sets/primitives",
        "#/sets/base",
        "#/modifiers/theme",
        "#/modifiers/input",
        "#/modifiers/motion",
        "#/modifiers/terminal",
      ].map(($ref) => ({ $ref })),
    },
    files: new Map(
      Object.entries({
        "primitives.json": {
          color: {
            $type: "color",
            white: { $value: colour(1, "#ffffff") },
            grey: { $value: colour(0.5693, "#777777") },
            black: { $value: colour(0, "#000000") },
            scrim: { $value: colour(0, "#000000", 0.3) },
          },
        },
        "base.json": BASE,
        "dark.json": {
          color: { bg: { $value: "{color.black}" }, text: { $root: { $value: "{color.white}" } } },
        },
        "more-light.json": { color: { text: { muted: { $value: "{color.black}" } } } },
        "more-dark.json": { color: { text: { muted: { $value: "{color.white}" } } } },
        "coarse.json": { size: { hit: { $value: px(44) } } },
        "reduced.json": { duration: { fast: { $value: { value: 0, unit: "ms" } } } },
        "terminal-light.json": {
          color: { $type: "color", terminal: { bg: { $value: "{color.white}" } } },
        },
        "terminal-dark.json": {
          color: { $type: "color", terminal: { bg: { $value: "{color.black}" } } },
        },
        ...files,
      }),
    ),
  };
}

const stylesheet = (s: Source) => {
  const { resolver, permutations } = load(s);
  return css(resolver, permutations);
};

describe("css", () => {
  const sheet = stylesheet(source());
  const block = (media: string) => sheet.slice(sheet.indexOf(`@media ${media}`)).split("\n}\n")[0];

  it("pairs a colour that differs by scheme as light-dark(), and writes one that doesn't once", () => {
    expect(sheet).toContain("  --color-bg: light-dark(oklch(1 0 0), oklch(0 0 0));\n");
    expect(sheet).toContain("  --color-border: oklch(0.5693 0 0);\n");
  });

  it("emits no primitive: they are inlined where they are aliased", () => {
    expect(sheet).not.toMatch(/--color-(white|grey|black|scrim):/);
    expect(sheet).toContain("--shadow-overlay: 0px 8px 32px 0px oklch(0 0 0 / 0.3);");
  });

  it("puts each mode's changes, and only those, in its media block", () => {
    expect(block("(prefers-contrast: more)")).toBe(
      "@media (prefers-contrast: more) {\n  :root {\n    --color-text-muted: light-dark(oklch(0 0 0), oklch(1 0 0));\n  }",
    );
    expect(block("(pointer: coarse)")).toContain("--size-hit: 44px;");
    expect(block("(pointer: coarse)")).not.toContain("--color");
    expect(block("(prefers-reduced-motion: reduce)")).toContain("--duration-fast: 0ms;");
  });

  it("draws each terminal set in its own scope, and none on :root, whatever the page's scheme", () => {
    expect(sheet).toContain(
      '[data-terminal="light"] {\n  color-scheme: light;\n  --color-terminal-bg: oklch(1 0 0);\n}',
    );
    expect(sheet).toContain(
      '[data-terminal="dark"] {\n  color-scheme: dark;\n  --color-terminal-bg: oklch(0 0 0);\n}',
    );
    expect(sheet.match(/--color-terminal-bg:/g)).toHaveLength(2);
  });

  it("draws a typography as the font shorthand and its letter spacing", () => {
    expect(sheet).toContain(
      '  --typography-label: 700 0.85rem/1.3 ui-monospace, "SF Mono", monospace;\n',
    );
    expect(sheet).toContain("  --typography-label-letter-spacing: -0.1px;\n");
    expect(sheet).toContain("  --font-weight-bold: 700;\n");
  });

  it("puts in a mode's block only the typography property it changes", () => {
    const s = source({
      "coarse.json": {
        size: { hit: { $value: px(44) } },
        typography: { label: { $value: { ...LABEL, letterSpacing: px(0) } } },
      },
    });
    const drawn = stylesheet(s);
    const coarse = drawn.slice(drawn.indexOf("@media (pointer: coarse)"));
    expect(coarse).toContain("--typography-label-letter-spacing: 0px;");
    expect(coarse).not.toContain("--typography-label:");
  });

  it("pins the scheme by data-theme", () => {
    expect(sheet).toContain(':root[data-theme="dark"] {\n  color-scheme: dark;\n}');
  });

  it("refuses a token two modes both change, which the cascade can't draw", () => {
    // Under coarse, the border follows muted text, which more contrast changes: the coarse block
    // can't hold the border both ways.
    const both = source({
      "coarse.json": {
        size: { hit: { $value: px(44) } },
        color: { border: { $value: "{color.text.muted}" } },
      },
    });
    expect(() => stylesheet(both)).toThrow(
      /color\.border under input=coarse,motion=full,terminal=light,theme=light-more-contrast/,
    );
  });

  it("refuses anything but a colour that differs by scheme", () => {
    const s = source({
      "dark.json": {
        color: { bg: { $value: "{color.black}" }, text: { $root: { $value: "{color.white}" } } },
        size: { hit: { $value: px(30) } },
      },
    });
    expect(() => stylesheet(s)).toThrow(/size\.hit differs by scheme/);
  });
});

describe("cssValue", () => {
  it("writes font sizes in rem, so the browser's text size scales them", () => {
    expect(
      cssValue("font.size.sm", { type: "dimension", value: { value: 13.6, unit: "px" } }),
    ).toBe("0.85rem");
    expect(cssValue("space.1", { type: "dimension", value: { value: 4, unit: "px" } })).toBe("4px");
  });

  it("quotes a family name but not a keyword", () => {
    expect(
      cssValue("font.family.mono", { type: "fontFamily", value: ["ui-monospace", "SF Mono"] }),
    ).toBe('ui-monospace, "SF Mono"');
  });

  it("writes a cubic Bézier and a duration as CSS does", () => {
    expect(cssValue("e", { type: "cubicBezier", value: [0.2, 0, 0, 1] })).toBe(
      "cubic-bezier(0.2, 0, 0, 1)",
    );
    expect(cssValue("d", { type: "duration", value: { value: 200, unit: "ms" } })).toBe("200ms");
  });

  it("writes a typography's size in rem, whatever its path", () => {
    const value = {
      fontFamily: ["system-ui"],
      fontSize: { value: 19, unit: "px" as const },
      fontWeight: 700,
      letterSpacing: { value: -0.19, unit: "px" as const },
      lineHeight: 1.25,
    };
    expect(cssValue("typography.heading", { type: "typography", value })).toBe(
      "700 1.1875rem/1.25 system-ui",
    );
  });
});

describe("colours", () => {
  it("holds the app's colours by theme context and the terminal's by set, no primitive", () => {
    const { theme, terminal } = colours(load(source()).permutations);
    expect(Object.keys(theme)).toEqual([
      "light",
      "dark",
      "light-more-contrast",
      "dark-more-contrast",
    ]);
    expect(theme["dark-more-contrast"]?.["color-text-muted"]).toEqual({
      l: 1,
      c: 0,
      h: 0,
      hex: "#ffffff",
    });
    expect(theme["light"]?.["color-white"]).toBeUndefined();
    expect(theme["light"]?.["color-terminal-bg"]).toBeUndefined();
    expect(terminal["dark"]).toEqual({ "color-terminal-bg": { l: 0, c: 0, h: 0, hex: "#000000" } });
  });
});

describe("webProblems", () => {
  it("finds none in a source the web can draw", () => {
    expect(webProblems(load(source()).resolver)).toEqual([]);
  });

  it("names a modifier or context it has no CSS for", () => {
    const more = source(
      {},
      { contexts: { fine: [], coarse: ref("coarse.json"), pen: [] }, default: "fine" },
    );
    expect(webProblems(load(more).resolver)).toEqual([
      "modifiers.input: the web draws exactly the contexts fine, coarse",
    ]);
  });
});

describe("terminalProblems", () => {
  it("finds none when only the terminal sets define the terminal's colours", () => {
    expect(terminalProblems(load(source()).permutations)).toEqual([]);
  });

  it("names a terminal colour defined elsewhere, or a set defining another token", () => {
    const s = source({
      "base.json": {
        ...BASE,
        color: { ...BASE.color, terminal: { cursor: { $value: "{color.black}" } } },
      },
      "terminal-dark.json": {
        color: {
          $type: "color",
          terminal: { bg: { $value: "{color.black}" } },
          border: { $value: "{color.white}" },
        },
      },
    });
    const found = terminalProblems(load(s).permutations);
    expect(found).toContain(
      "color.terminal.cursor: the terminal's colours come only from the terminal sets, not base",
    );
    expect(found).toContain("color.border: a terminal set defines only color.terminal.*");
  });
});

describe("modeColourProblems", () => {
  it("finds none when only theme contexts change colours", () => {
    expect(modeColourProblems(load(source()).permutations)).toEqual([]);
  });

  it("names a colour an input or motion context changes, which the resolved colours miss", () => {
    const s = source({
      "coarse.json": {
        size: { hit: { $value: px(44) } },
        color: { bg: { $value: "{color.grey}" } },
      },
      "reduced.json": {
        duration: { fast: { $value: { value: 0, unit: "ms" } } },
        color: { border: { $value: "{color.black}" } },
      },
    });
    expect(modeColourProblems(load(s).permutations).toSorted()).toEqual([
      "color.bg: input:coarse changes a colour, and only a theme context may",
      "color.border: motion:reduced changes a colour, and only a theme context may",
    ]);
  });
});

describe("terminalSchemeProblems", () => {
  it("finds none when each terminal set resolves the same under every page mode", () => {
    expect(terminalSchemeProblems(load(source()).permutations)).toEqual([]);
  });

  it("names a terminal colour the page's scheme reaches through a primitive it aliases", () => {
    const s = source({
      "dark.json": {
        color: {
          bg: { $value: "{color.black}" },
          text: { $root: { $value: "{color.white}" } },
          white: { $value: "{color.grey}" },
        },
      },
    });
    expect(terminalSchemeProblems(load(s).permutations)).toEqual([
      "color.terminal.bg in the light set: differs by the page's modes (oklch(1 0 0), oklch(0.5693 0 0)), and the terminal can't",
    ]);
  });
});
