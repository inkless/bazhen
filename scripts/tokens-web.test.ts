import { describe, expect, it } from "vitest";
import { load, readResolver, type Json, type Source } from "./token-source.ts";
import {
  colours,
  css,
  cssValue,
  fallbackMetrics,
  fontFaces,
  modeColourProblems,
  primitives,
  SAMPLE,
  terminalProblems,
  terminalSchemeProblems,
  themeColourProblems,
  themesOf,
  type WebFont,
  webProblems,
  webStack,
} from "./tokens-web.ts";
import type { Woff2 } from "./woff2.ts";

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
function source(files: Record<string, Json> = {}, input?: Json) {
  return {
    resolver: {
      version: "2025.10",
      $extensions: { "me.guangda.bazhen": { themes: { bazhen: "Bazhen" } } },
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

const CLAY = {
  "clay-light.json": {
    color: {
      $type: "color",
      bg: { $value: colour(0.9, "#dedede") },
      text: { $root: { $value: "{color.black}" }, muted: { $value: "{color.text.$root}" } },
      border: { $value: "{color.text.muted}" },
    },
  },
  "clay-dark.json": {
    color: {
      $type: "color",
      bg: { $value: colour(0.2, "#161616") },
      text: { $root: { $value: "{color.white}" }, muted: { $value: "{color.text.$root}" } },
      border: { $value: "{color.text.muted}" },
    },
  },
  "clay-more-light.json": { color: { text: { muted: { $value: colour(0.1, "#030303") } } } },
  "clay-more-dark.json": { color: { text: { muted: { $value: colour(0.8, "#bebebe") } } } },
  "clay-terminal-light.json": {
    color: { $type: "color", terminal: { bg: { $value: colour(0.9, "#dedede") } } },
  },
  "clay-terminal-dark.json": {
    color: { $type: "color", terminal: { bg: { $value: colour(0.2, "#161616") } } },
  },
} satisfies Record<string, Json>;

/** `source` with a second theme, clay; each of its files overridable by name. */
function themed(files: Record<string, Json> = {}, leftOut: readonly string[] = []): Source {
  const plain = source({ ...CLAY, ...files });
  const { modifiers } = plain.resolver;
  const kept = (contexts: Record<string, Json>) =>
    Object.fromEntries(Object.entries(contexts).filter(([name]) => !leftOut.includes(name)));
  return {
    ...plain,
    resolver: {
      ...plain.resolver,
      $extensions: { "me.guangda.bazhen": { themes: { bazhen: "Bazhen", clay: "Clay" } } },
      modifiers: {
        ...modifiers,
        theme: {
          ...modifiers.theme,
          contexts: kept({
            ...modifiers.theme.contexts,
            "clay-light": ref("clay-light.json"),
            "clay-dark": ref("clay-dark.json"),
            "clay-light-more-contrast": [...ref("clay-light.json"), ...ref("clay-more-light.json")],
            "clay-dark-more-contrast": [...ref("clay-dark.json"), ...ref("clay-more-dark.json")],
          }),
        },
        terminal: {
          ...modifiers.terminal,
          contexts: kept({
            ...modifiers.terminal.contexts,
            "clay-light": ref("clay-terminal-light.json"),
            "clay-dark": ref("clay-terminal-dark.json"),
          }),
        },
      },
    },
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
      '  --typography-label: 700 0.85rem/1.105rem ui-monospace, "SF Mono", monospace;\n',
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

describe("css with a second theme", () => {
  const sheet = stylesheet(themed());

  it("leaves everything it writes for the first as it is without the second", () => {
    expect(sheet.startsWith(stylesheet(source()).trimEnd())).toBe(true);
  });

  it("draws the theme's colours, and only those that differ, under data-colors", () => {
    expect(sheet).toContain(
      [
        '[data-colors="clay"] {',
        "  --color-bg: light-dark(oklch(0.9 0 0), oklch(0.2 0 0));",
        "  --color-text-muted: light-dark(oklch(0 0 0), oklch(1 0 0));",
        "  --color-border: light-dark(oklch(0 0 0), oklch(1 0 0));",
        "}",
      ].join("\n"),
    );
  });

  it("draws its own colours for more contrast, over the first theme's", () => {
    expect(sheet).toContain(
      [
        "@media (prefers-contrast: more) {",
        '  [data-colors="clay"] {',
        "    --color-text-muted: light-dark(oklch(0.1 0 0), oklch(0.8 0 0));",
        "    --color-border: light-dark(oklch(0.1 0 0), oklch(0.8 0 0));",
        "  }",
        "}",
      ].join("\n"),
    );
  });

  it("draws its terminal sets where a terminal stands in the theme", () => {
    expect(sheet).toContain(
      '[data-colors="clay"] [data-terminal="dark"] {\n  --color-terminal-bg: oklch(0.2 0 0);\n}',
    );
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
      "700 1.1875rem/1.484375rem system-ui",
    );
  });
});

/** What `primitives` makes of a source whose base has `colours` too. */
const primitivesWith = (more: Record<string, Json> = {}) =>
  primitives(
    load(source({ "base.json": { ...BASE, color: { ...BASE.color, ...more } } })).permutations,
  );

describe("primitives", () => {
  it("holds every primitive's colour, a translucent one with its opacity", () => {
    expect(primitivesWith().colours).toEqual({
      white: { css: "oklch(1 0 0)", hex: "#ffffff" },
      grey: { css: "oklch(0.5693 0 0)", hex: "#777777" },
      black: { css: "oklch(0 0 0)", hex: "#000000" },
      scrim: { css: "oklch(0 0 0 / 0.3)", hex: "#000000" },
    });
  });

  it("names the primitive each colour comes from, in each scheme and each terminal set", () => {
    const { theme, terminal } = primitivesWith();
    expect(theme).toEqual({
      light: {
        "color-bg": "white",
        "color-text": "black",
        "color-text-muted": "grey",
        "color-border": "grey",
      },
      dark: {
        "color-bg": "black",
        "color-text": "white",
        "color-text-muted": "grey",
        "color-border": "grey",
      },
    });
    expect(terminal).toEqual({
      light: { "color-terminal-bg": "white" },
      dark: { "color-terminal-bg": "black" },
    });
  });

  it("follows an alias of another semantic colour to its primitive", () => {
    const { theme } = primitivesWith({ link: { $value: "{color.text.$root}" } });
    expect(theme).toMatchObject({
      light: { "color-link": "black" },
      dark: { "color-link": "white" },
    });
  });

  it("names none for a colour of its own, or for an alias that ends at one", () => {
    const { theme } = primitivesWith({
      // Black's own value, which only following the alias tells from black.
      own: { $value: colour(0, "#000000") },
      link: { $value: "{color.own}" },
    });
    expect(theme).toEqual(primitivesWith().theme);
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

describe("themesOf", () => {
  it("names the first theme and each the resolver adds, in its order", () => {
    expect(themesOf(load(source()).resolver)).toEqual(["bazhen"]);
    expect(themesOf(load(themed()).resolver)).toEqual(["bazhen", "clay"]);
  });
});

/** What is wrong with a second theme whose files are `files` where they differ from CLAY. */
const clayProblems = (files: Record<string, Json>) =>
  themeColourProblems(load(themed(files)).permutations);

describe("themeColourProblems", () => {
  it("finds none in a theme that sets every colour, nor in base's alias of one it sets", () => {
    const card = { $type: "color", $value: "{color.bg}" };
    expect(clayProblems({ "base.json": { ...BASE, card } })).toEqual([]);
  });

  it("names a colour a theme leaves as the first theme has it", () => {
    const { bg: _, ...rest } = CLAY["clay-dark.json"].color;
    expect(clayProblems({ "clay-dark.json": { color: rest } })).toEqual([
      "color.bg: clay-dark doesn't set it, and would draw base's",
      "color.bg: clay-dark-more-contrast doesn't set it, and would draw base's",
    ]);
  });

  it("names what a theme sets that is no colour", () => {
    const light = CLAY["clay-more-light.json"];
    expect(
      clayProblems({ "clay-more-light.json": { ...light, size: { hit: { $value: px(30) } } } }),
    ).toEqual(["size.hit: clay-light-more-contrast sets it, and a theme sets only colours"]);
  });
});

describe("webProblems", () => {
  it("finds none in a second theme with every scheme and contrast, and both terminal sets", () => {
    expect(webProblems(load(themed()).resolver)).toEqual([]);
  });

  it("names a context of a theme the resolver doesn't name, and a first theme that isn't", () => {
    const { resolver } = load(themed());
    const without = new Map([...resolver.themes].filter(([name]) => name !== "clay"));
    expect(webProblems({ ...resolver, themes: without })).toContain(
      "modifiers.terminal: clay-dark is no theme's: name the theme in $extensions",
    );
    const reversed = new Map([...resolver.themes].toReversed());
    expect(webProblems({ ...resolver, themes: reversed })).toEqual([
      "$extensions: the first of its themes must be bazhen",
    ]);
  });

  it("names each context a second theme lacks", () => {
    const { resolver } = themed({}, ["clay-dark-more-contrast", "clay-light"]);
    expect(webProblems(readResolver(resolver))).toEqual([
      "modifiers.theme: clay has no clay-light",
      "modifiers.theme: clay has no clay-dark-more-contrast",
      "modifiers.terminal: clay has no clay-light",
    ]);
  });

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

/** Liberation Sans's advances, as Arial has them, for the characters of `SAMPLE`. */
const ARIAL_ADVANCES: Record<string, number> = {
  " ": 569,
  T: 1251,
  a: 1139,
  b: 1139,
  c: 1024,
  d: 1139,
  e: 1139,
  f: 569,
  g: 1139,
  h: 1139,
  i: 455,
  j: 455,
  k: 1024,
  l: 455,
  m: 1706,
  n: 1139,
  o: 1139,
  p: 1139,
  q: 1139,
  r: 682,
  s: 1024,
  t: 569,
  u: 1139,
  v: 1024,
  w: 1479,
  x: 1024,
  y: 1024,
  z: 1024,
};

/**
 * A font of a 1000-unit em whose every sample character is `wider` times Arial's, at the given
 * vertical metrics.
 */
function font(wider: number, vertical = { ascender: 1000, descender: -250, lineGap: 0 }): Woff2 {
  const chars = Object.keys(ARIAL_ADVANCES);
  return {
    unitsPerEm: 1000,
    ...vertical,
    advances: chars.map((c) => ((ARIAL_ADVANCES[c] ?? 0) * 1000 * wider) / 2048),
    glyphOf: (cp) => {
      const i = chars.indexOf(String.fromCodePoint(cp));
      return i < 0 ? undefined : i;
    },
  };
}

/** `face` without a glyph for `char`. */
const without = (face: Woff2, char: string): Woff2 => ({
  ...face,
  glyphOf: (cp) => (cp === char.codePointAt(0) ? undefined : face.glyphOf(cp)),
});

describe("fallbackMetrics", () => {
  it("scales Arial by how much wider the font draws the sample", () => {
    expect(fallbackMetrics(font(1)).sizeAdjust).toBeCloseTo(1, 10);
    expect(fallbackMetrics(font(1.1)).sizeAdjust).toBeCloseTo(1.1, 10);
    expect(fallbackMetrics(font(0.9)).sizeAdjust).toBeCloseTo(0.9, 10);
  });

  it("gives the font's line box as fractions of the scaled em, the descent positive", () => {
    const m = fallbackMetrics(font(1.25, { ascender: 900, descender: -300, lineGap: 100 }));
    expect([m.ascent, m.descent, m.lineGap].map((x) => Number(x.toFixed(6)))).toEqual([
      0.72, 0.24, 0.08,
    ]);
  });

  it("refuses a font without a glyph the sample needs", () => {
    expect(SAMPLE).toContain("q");
    expect(() => fallbackMetrics(without(font(1), "q"))).toThrow('no advance for "q"');
  });
});

const FACE: WebFont = {
  family: "Face",
  faces: [
    { url: "../fonts/Face-Regular.woff2", weight: 400 },
    { url: "../fonts/Face-Bold.woff2", weight: 700 },
  ],
  regular: font(1.05, { ascender: 1005, descender: -295, lineGap: 0 }),
};

describe("fontFaces", () => {
  const faces = fontFaces([FACE]);

  it("loads each face by its weight, swapping in when it arrives", () => {
    expect(faces).toContain(
      [
        "@font-face {",
        '  font-family: "Face";',
        '  src: url("../fonts/Face-Bold.woff2") format("woff2");',
        "  font-weight: 700;",
        "  font-style: normal;",
        "  font-display: swap;",
        "}",
      ].join("\n"),
    );
    expect(faces.match(/font-family: "Face";/g)).toHaveLength(2);
  });

  it("gives a variable face its range of weights", () => {
    const variable = fontFaces([
      { ...FACE, faces: [{ url: "../fonts/Face-Variable.woff2", weight: [100, 900] }] },
    ]);
    expect(variable).toContain("  font-weight: 100 900;");
  });

  it("draws the fallback from Arial or its metric twins, fitted to the 400 face", () => {
    expect(faces).toContain(
      [
        "@font-face {",
        '  font-family: "Face Fallback";',
        '  src: local("Arial"), local("Liberation Sans"), local("Arimo");',
        "  size-adjust: 105%;",
        "  ascent-override: 95.71%;",
        "  descent-override: 28.1%;",
        "  line-gap-override: 0%;",
        "}",
      ].join("\n"),
    );
  });
});

describe("webStack", () => {
  it("follows a bundled family with its fallback face and the system's sans", () => {
    expect(webStack(["Face"], new Set(["Face"]))).toEqual([
      "Face",
      "Face Fallback",
      "system-ui",
      "sans-serif",
    ]);
  });

  it("leaves a family it doesn't bundle, and doesn't repeat a name", () => {
    expect(webStack(["Other", "sans-serif"], new Set(["Face"]))).toEqual(["Other", "sans-serif"]);
    expect(webStack(["Face", "sans-serif"], new Set(["Face"]))).toEqual([
      "Face",
      "Face Fallback",
      "system-ui",
      "sans-serif",
    ]);
  });
});

describe("css with a bundled font", () => {
  const withFace = source({
    "base.json": {
      ...BASE,
      font: { ...BASE.font, family: { $type: "fontFamily", mono: { $value: "Face" } } },
    },
  });
  const { resolver, permutations } = load(withFace);
  const sheet = css(resolver, permutations, [FACE]);

  it("writes the faces before the tokens, and none without a bundled font", () => {
    expect(sheet.indexOf("@font-face")).toBeGreaterThan(0);
    expect(sheet.indexOf("@font-face")).toBeLessThan(sheet.indexOf(":root {"));
    expect(css(resolver, permutations)).not.toContain("@font-face");
  });

  it("draws the bundled family's stack in the family token and in a typography that aliases it", () => {
    const stack = 'Face, "Face Fallback", system-ui, sans-serif';
    expect(sheet).toContain(`  --font-family-mono: ${stack};\n`);
    expect(sheet).toContain(`  --typography-label: 700 0.85rem/1.105rem ${stack};\n`);
    expect(css(resolver, permutations)).toContain("  --font-family-mono: Face;\n");
  });
});
