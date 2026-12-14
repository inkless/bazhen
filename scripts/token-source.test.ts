import { describe, expect, it } from "vitest";
import {
  choices,
  fillHex,
  load,
  parseJson,
  problemsOf,
  serialize,
  type Json,
  type Source,
} from "./token-source.ts";

const WHITE = { colorSpace: "oklch", components: [1, 0, 0], hex: "#ffffff" };
const BLACK = { colorSpace: "oklch", components: [0, 0, 0], hex: "#000000" };

/** A source of one set and one two-context modifier, its files overridable by name. */
function source(files: Record<string, Json> = {}, resolver: Record<string, Json> = {}): Source {
  return {
    resolver: {
      version: "2025.10",
      sets: { base: { sources: [{ $ref: "base.tokens.json" }] } },
      modifiers: {
        scheme: {
          contexts: { light: [], dark: [{ $ref: "dark.tokens.json" }] },
          default: "light",
        },
      },
      resolutionOrder: [{ $ref: "#/sets/base" }, { $ref: "#/modifiers/scheme" }],
      ...resolver,
    },
    files: new Map(
      Object.entries({
        "base.tokens.json": {
          color: {
            $type: "color",
            white: { $value: WHITE },
            black: { $value: BLACK },
            text: { $root: { $value: "{color.black}" }, muted: { $value: "{color.text.$root}" } },
          },
          space: { $type: "dimension", "1": { $value: { value: 4, unit: "px" } } },
        },
        "dark.tokens.json": { color: { text: { $root: { $value: "{color.white}" } } } },
        ...files,
      }),
    ),
  };
}

const problems = (s: Source): readonly string[] => {
  try {
    load(s);
    return [];
  } catch (e) {
    return problemsOf(e);
  }
};

const LABEL: Record<string, Json> = {
  fontFamily: "{font.family.sans}",
  fontSize: "{font.size.sm}",
  fontWeight: "{font.weight.bold}",
  letterSpacing: { value: -0.1, unit: "px" },
  lineHeight: 1.3,
};

/** A source with a font weight and a typography that aliases it, each overridable. */
const typed = ({ weight = 700, label = LABEL }: { weight?: Json; label?: Json } = {}) =>
  source(
    {
      "type.tokens.json": {
        font: {
          family: { $type: "fontFamily", sans: { $value: ["system-ui", "sans-serif"] } },
          size: { $type: "dimension", sm: { $value: { value: 13, unit: "px" } } },
          weight: { $type: "fontWeight", bold: { $value: weight } },
        },
        typography: { $type: "typography", label: { $value: label } },
      },
    },
    { sets: { base: { sources: [{ $ref: "base.tokens.json" }, { $ref: "type.tokens.json" }] } } },
  );

/** A source whose dark mode defines a colour under `key`. */
const named = (key: string) =>
  source({ "dark.tokens.json": { color: { [key]: { $value: "{color.white}" } } } });

const at = (s: Source, scheme: string) =>
  load(s).permutations.find((p) => p.choice["scheme"] === scheme)?.tokens;

describe("load", () => {
  it("resolves each permutation: a mode overrides, and an alias follows what it names", () => {
    const light = at(source(), "light");
    const dark = at(source(), "dark");
    expect(light?.get("color.text.muted")?.resolved.value).toEqual(BLACK);
    expect(dark?.get("color.text.muted")?.resolved.value).toEqual(WHITE);
    expect(dark?.get("color.text.$root")?.from).toBe("scheme:dark");
  });

  it("names a token by its path, without $root", () => {
    const tokens = at(source(), "light");
    expect(tokens?.get("color.text.$root")?.name).toBe("color-text");
    expect(tokens?.get("color.text.muted")?.name).toBe("color-text-muted");
  });

  it("finds nothing wrong in a valid source", () => {
    expect(problems(source())).toEqual([]);
  });

  it("refuses an alias cycle", () => {
    const cycle = source({
      "dark.tokens.json": {
        color: {
          white: { $value: "{color.text.muted}" },
          text: { $root: { $value: "{color.white}" } },
        },
      },
    });
    expect(problems(cycle).join("\n")).toMatch(/alias cycle/);
  });

  it("refuses an alias to nothing, or to a token of another type", () => {
    const nothing = source({
      "dark.tokens.json": { color: { text: { $root: { $value: "{color.grey}" } } } },
    });
    expect(problems(nothing).join("\n")).toMatch(/\{color\.grey\}, which isn't defined/);
    const wrongType = source({
      "dark.tokens.json": { color: { text: { $root: { $value: "{space.1}" } } } },
    });
    expect(problems(wrongType).join("\n")).toMatch(/a dimension, where a color belongs/);
  });

  it("refuses a $type it doesn't read", () => {
    const s = source({
      "dark.tokens.json": { gradient: { $type: "gradient", a: { $value: [] } } },
    });
    expect(problems(s).join("\n")).toMatch(/\$type "gradient", not one read here/);
  });

  it("refuses a hex that isn't its components', or none", () => {
    const wrong = source({
      "dark.tokens.json": { color: { white: { $value: { ...WHITE, hex: "#fefefe" } } } },
    });
    expect(problems(wrong).join("\n")).toMatch(/hex is #fefefe, its components make #ffffff/);
    const { hex: _, ...noHex } = WHITE;
    const missing = source({ "dark.tokens.json": { color: { white: { $value: noHex } } } });
    expect(problems(missing).join("\n")).toMatch(/hex is missing/);
  });

  it("refuses a colour outside sRGB", () => {
    const vivid = { colorSpace: "oklch", components: [0.7, 0.3, 258], hex: "#000000" };
    const s = source({ "dark.tokens.json": { color: { white: { $value: vivid } } } });
    expect(problems(s).join("\n")).toMatch(/outside sRGB/);
  });

  it("refuses a token only one permutation defines: a mode only overrides", () => {
    const extra = source({
      "dark.tokens.json": { color: { $type: "color", glow: { $value: WHITE } } },
    });
    expect(problems(extra).join("\n")).toMatch(/color\.glow is defined under .* not both/);
  });

  it("refuses two paths that make the same name", () => {
    const s = source({
      "base.tokens.json": {
        space: {
          $type: "dimension",
          "a-b": { $value: { value: 1, unit: "px" } },
          a: { b: { $value: { value: 2, unit: "px" } } },
        },
      },
      "dark.tokens.json": {},
    });
    expect(problems(s).join("\n")).toMatch(/share the name space-a-b/);
  });

  it("refuses a resolver of another version, or a set it never applies", () => {
    expect(problems(source({}, { version: "2024.01" })).join("\n")).toMatch(/version/);
    const unused = source(
      {},
      { sets: { base: { sources: [{ $ref: "base.tokens.json" }] }, more: { sources: [] } } },
    );
    expect(problems(unused).join("\n")).toMatch(/set more is never applied/);
  });

  it("refuses a name that isn't lowercase letters, digits and hyphens", () => {
    for (const key of ["x: red; background", "x/*", "Glow", "-x"]) {
      expect(problems(named(key)).join("\n")).toContain(
        `color.${key}: a name here is lowercase letters, digits and hyphens`,
      );
    }
  });

  it("refuses a $ member it doesn't read, such as a misspelt $value", () => {
    const typo = source({
      "dark.tokens.json": { color: { text: { $root: { $vlaue: "{color.white}" } } } },
    });
    expect(problems(typo).join("\n")).toContain(
      "dark.tokens.json: color.text.$root has $vlaue, not a member read here",
    );
    const extended = source({ "dark.tokens.json": { color: { $extends: "{color}" } } });
    expect(problems(extended).join("\n")).toContain("color has $extends, not a member read here");
  });

  it("refuses a mode that changes a token's $type", () => {
    const s = source({
      "dark.tokens.json": { space: { "1": { $type: "number", $value: 4 } } },
    });
    expect(problems(s).join("\n")).toMatch(/space\.1 is a dimension under .* and a number under/);
  });

  it("resolves a typography's aliased members, and a font weight", () => {
    const tokens = load(typed()).permutations[0]?.tokens;
    expect(tokens?.get("font.weight.bold")?.resolved).toEqual({ type: "fontWeight", value: 700 });
    expect(tokens?.get("typography.label")?.resolved).toEqual({
      type: "typography",
      value: {
        fontFamily: ["system-ui", "sans-serif"],
        fontSize: { value: 13, unit: "px" },
        fontWeight: 700,
        letterSpacing: { value: -0.1, unit: "px" },
        lineHeight: 1.3,
      },
    });
    expect(problems(typed())).toEqual([]);
  });

  it("refuses a font weight outside 1 to 1000, or a keyword", () => {
    for (const weight of [0, 1001, "bold"]) {
      expect(problems(typed({ weight })).join("\n")).toContain(
        "font.weight.bold: a font weight here is a number from 1 to 1000",
      );
    }
    expect(problems(typed({ weight: 1000 }))).toEqual([]);
  });

  it("refuses a typography missing a member, or with one it doesn't read", () => {
    const { lineHeight: _, ...short } = LABEL;
    for (const label of [short, { ...LABEL, textCase: "upper" }]) {
      expect(problems(typed({ label })).join("\n")).toContain(
        "typography.label: a typography is exactly {fontFamily, fontSize, fontWeight, letterSpacing, lineHeight}",
      );
    }
  });

  it("refuses a typography member of the wrong type", () => {
    expect(problems(typed({ label: { ...LABEL, fontSize: "{color.black}" } })).join("\n")).toMatch(
      /typography\.label: aliases \{color\.black\}, a color, where a dimension belongs/,
    );
    expect(problems(typed({ label: { ...LABEL, lineHeight: "1.3" } })).join("\n")).toContain(
      "typography.label.lineHeight: expected a number",
    );
  });

  it("refuses a file the resolver doesn't name", () => {
    const s = source({ "stray.tokens.json": {} });
    expect(problems(s).join("\n")).toMatch(/stray\.tokens\.json: the resolver doesn't name it/);
  });
});

describe("choices", () => {
  it("is every combination of the modifiers' contexts", () => {
    const two = source(
      {},
      {
        modifiers: {
          scheme: {
            contexts: { light: [], dark: [{ $ref: "dark.tokens.json" }] },
            default: "light",
          },
          motion: { contexts: { full: [], reduced: [] }, default: "full" },
        },
        resolutionOrder: [
          { $ref: "#/sets/base" },
          { $ref: "#/modifiers/scheme" },
          { $ref: "#/modifiers/motion" },
        ],
      },
    );
    expect(load(two).permutations.map((p) => p.choice)).toEqual([
      { scheme: "light", motion: "full" },
      { scheme: "light", motion: "reduced" },
      { scheme: "dark", motion: "full" },
      { scheme: "dark", motion: "reduced" },
    ]);
    expect(choices(load(source()).resolver)).toHaveLength(2);
  });
});

describe("fillHex", () => {
  const { hex: _, ...noHex } = WHITE;
  const doc: Json = {
    color: { $type: "color", a: { $value: noHex }, b: { $value: { ...BLACK, hex: "#123456" } } },
  };

  it("writes each colour's hex from its components, and only that", () => {
    expect(fillHex(doc)).toEqual({
      color: { $type: "color", a: { $value: WHITE }, b: { $value: BLACK } },
    });
  });

  it("changes nothing the second time", () => {
    const once = serialize(fillHex(doc));
    expect(serialize(fillHex(parseJson(once)))).toBe(once);
    expect(once).not.toBe(serialize(doc));
  });
});

describe("serialize", () => {
  it("opens groups and tokens, $ members first, and keeps a value that fits on its line", () => {
    const text = serialize({
      space: { "1": { $value: { value: 4, unit: "px" } }, $type: "dimension" },
    });
    expect(text).toBe(
      [
        "{",
        '  "space": {',
        '    "$type": "dimension",',
        '    "1": {',
        '      "$value": { "value": 4, "unit": "px" }',
        "    }",
        "  }",
        "}",
        "",
      ].join("\n"),
    );
  });

  it("opens a value too long for one line", () => {
    const long = {
      $value: {
        colorSpace: "oklch",
        components: [0, 0, 0],
        alpha: 0.55,
        hex: "#000000",
        x: "y".repeat(40),
      },
    };
    expect(
      serialize({ a: long })
        .split("\n")
        .every((line) => line.length <= 100),
    ).toBe(true);
    expect(serialize({ a: long })).toContain('"alpha": 0.55,\n');
  });
});
