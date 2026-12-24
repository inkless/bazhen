// The web's outputs from the resolved token source (token-source.ts): the stylesheet the app
// loads, and the resolved colours for code that needs a colour as a value (the contrast test,
// xterm.js's theme, the gallery).

import type {
  Choice,
  Colour,
  FaceWeight,
  Resolver,
  Shadow,
  Token,
  Typography,
  Value,
} from "./token-source.ts";
import type { Woff2 } from "./woff2.ts";

/**
 * The modifiers the web knows how to draw, and the contexts each must have. `theme` holds the
 * page's scheme and contrast in one modifier, because a resolver's modifier can't depend on
 * another's context.
 */
const MODIFIERS = {
  theme: ["light", "dark", "light-more-contrast", "dark-more-contrast"],
  input: ["fine", "coarse"],
  motion: ["full", "reduced"],
  terminal: ["light", "dark"],
} as const;

type Scheme = "light" | "dark";

/**
 * The terminal set a page permutation is resolved with. Any would do: the app's tokens never
 * depend on it (`terminalProblems`), and the terminal's are drawn apart, under `[data-terminal]`.
 */
const PAGE_TERMINAL = MODIFIERS.terminal[0];

/** The permutation one side of a block draws: the page's scheme, and what the block changes. */
const page = (scheme: Scheme, change: Choice = {}): Choice => ({
  theme: scheme,
  input: "fine",
  motion: "full",
  terminal: PAGE_TERMINAL,
  ...change,
});

/** Each block of the stylesheet: the media it applies under, and the choice it draws. */
const BLOCKS = [
  { media: undefined, choice: (s: Scheme) => page(s) },
  {
    media: "(prefers-contrast: more)",
    choice: (s: Scheme) => page(s, { theme: `${s}-more-contrast` }),
  },
  { media: "(pointer: coarse)", choice: (s: Scheme) => page(s, { input: "coarse" }) },
  {
    media: "(prefers-reduced-motion: reduce)",
    choice: (s: Scheme) => page(s, { motion: "reduced" }),
  },
] as const;

const TERMINAL = "color.terminal.";
/** Primitives are inlined into the tokens that alias them, so no screen can name one. */
const PRIMITIVES = "primitives";

/** The problems that keep the resolver from being drawn as CSS. */
export function webProblems(r: Resolver): string[] {
  const problems: string[] = [];
  const known = new Map<string, readonly string[]>(Object.entries(MODIFIERS));
  for (const [name, m] of r.modifiers) {
    const want = known.get(name);
    const have = [...m.contexts.keys()];
    if (want === undefined) problems.push(`modifiers.${name}: the web has no CSS for it`);
    else if (want.length !== have.length || want.some((c) => !have.includes(c))) {
      problems.push(`modifiers.${name}: the web draws exactly the contexts ${want.join(", ")}`);
    }
  }
  for (const name of known.keys()) {
    if (!r.modifiers.has(name)) problems.push(`modifiers.${name}: missing, and the web draws it`);
  }
  if (!r.sets.has(PRIMITIVES)) problems.push(`sets.${PRIMITIVES}: missing`);
  return problems;
}

const num = (n: number) => String(n);

export const oklch = ({ components: [l, c, h], alpha }: Colour) =>
  `oklch(${num(l)} ${num(c)} ${num(h)}${alpha === undefined || alpha === 1 ? "" : ` / ${num(alpha)}`})`;

/** Font sizes are px in the source and rem on the web, so the browser's text size scales them. */
const REM = /^font\.size\./;
const FAMILY_KEYWORD = /^[a-z-]+$/i;

const shadowCss = (layers: readonly Shadow[]) =>
  layers
    .map((s) =>
      [
        ...(s.inset === true ? ["inset"] : []),
        ...[s.offsetX, s.offsetY, s.blur, s.spread].map((d) => `${num(d.value)}px`),
        oklch(s.color),
      ].join(" "),
    )
    .join(", ");

const families = (names: readonly string[]) =>
  names.map((n) => (FAMILY_KEYWORD.test(n) ? n : JSON.stringify(n))).join(", ");

const rem = (px: number) => `${num(px / 16)}rem`;

// A length, not the source's ratio: Lightning CSS keeps five decimals of a number, and 14 px by
// 1.42857 is short of a 20 px line. Rounded, as size by ratio need not come out whole in floats.
const lineHeight = (t: Typography) =>
  rem(Math.round(t.fontSize.value * t.lineHeight * 1000) / 1000);

/** A typography as the `font` shorthand, which has no place for its letter spacing. */
const font = (t: Typography) =>
  `${num(t.fontWeight)} ${rem(t.fontSize.value)}/${lineHeight(t)} ${families(t.fontFamily)}`;

/** One resolved value as CSS; a typography's letter spacing is left to `cssProperties`. */
export function cssValue(path: string, v: Value): string {
  switch (v.type) {
    case "color":
      return oklch(v.value);
    case "dimension":
      return REM.test(path) ? rem(v.value.value) : `${num(v.value.value)}px`;
    case "fontFamily":
      return families(v.value);
    case "number":
    case "fontWeight":
      return num(v.value);
    case "duration":
      return `${num(v.value.value)}${v.value.unit}`;
    case "cubicBezier":
      return `cubic-bezier(${v.value.map(num).join(", ")})`;
    case "shadow":
      return shadowCss(v.value);
    case "typography":
      return font(v.value);
  }
  return v satisfies never;
}

/**
 * The custom properties one token is drawn as, each by the suffix it adds to the token's name:
 * one, or for a typography two, `font: var(--typography-x)` and
 * `letter-spacing: var(--typography-x-letter-spacing)`.
 */
export function cssProperties(path: string, v: Value): { suffix: string; value: string }[] {
  const main = { suffix: "", value: cssValue(path, v) };
  if (v.type !== "typography") return [main];
  return [main, { suffix: "-letter-spacing", value: `${num(v.value.letterSpacing.value)}px` }];
}

const decls = (lines: readonly { name: string; value: string }[], indent: string) =>
  lines.map((l) => `${indent}--${l.name}: ${l.value};`).join("\n");

type Lookup = (choice: Choice) => ReadonlyMap<string, Token>;

/** A property's declaration in one block: `light-dark()` when the schemes differ. */
function declaration(path: string, light: Token, l: string, d: string): string {
  if (l === d) return l;
  if (light.resolved.type !== "color") {
    throw new Error(`${path} differs by scheme, and only a colour can (light-dark())`);
  }
  return `light-dark(${l}, ${d})`;
}

const schemeOf = (theme: string): Scheme => (theme.startsWith("dark") ? "dark" : "light");

const key = (c: Choice) =>
  Object.keys(c)
    .toSorted()
    .map((k) => `${k}=${c[k]}`)
    .join(",");

/** A bundled family, as the stylesheet loads it. */
export interface WebFont {
  readonly family: string;
  /** Each face's file, by its URL from the stylesheet. */
  readonly faces: readonly { readonly url: string; readonly weight: FaceWeight }[];
  /** The 400 face, which the metric-matched fallback is fitted to. */
  readonly regular: Woff2;
}

/** What the web falls back to after a bundled family and its metric-matched face. */
const SANS_TAIL = ["system-ui", "sans-serif"];
export const fallbackFamily = (family: string) => `${family} Fallback`;

/**
 * The metric-matched fallback's local faces: Arial, and Liberation Sans and Arimo, which are
 * drawn to Arial's metrics, for Linux, which has no Arial.
 */
const FALLBACK_LOCAL = ["Arial", "Liberation Sans", "Arimo"];

/** Running English, mostly lower case, which the fallback's width is fitted on. */
export const SAMPLE =
  "The quick brown fox jumps over the lazy dog while five boxing wizards jump quickly and agents wait in shells";

/**
 * Arial's em and advances for each character of `SAMPLE`, as Liberation Sans 2.1.5 Regular has
 * them: it is drawn to Arial's metrics, and its file is free to measure. Arial isn't committed,
 * so these are.
 */
const ARIAL = {
  unitsPerEm: 2048,
  advances: new Map(
    Object.entries({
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
    }),
  ),
};

/** The mean advance of `SAMPLE`, in ems. */
function sampleWidth(advanceOf: (char: string) => number | undefined, unitsPerEm: number): number {
  const chars = SAMPLE.split("");
  const total = chars.reduce((sum, char) => {
    const advance = advanceOf(char);
    if (advance === undefined) throw new Error(`no advance for ${JSON.stringify(char)}`);
    return sum + advance;
  }, 0);
  return total / chars.length / unitsPerEm;
}

export interface FallbackMetrics {
  readonly sizeAdjust: number;
  readonly ascent: number;
  readonly descent: number;
  readonly lineGap: number;
}

/**
 * The overrides that draw Arial at `face`'s width and line box: scaled so `SAMPLE` is as wide,
 * and with `face`'s vertical metrics, as fractions of the scaled em.
 */
export function fallbackMetrics(face: Woff2): FallbackMetrics {
  const own = sampleWidth((char) => {
    const glyph = face.glyphOf(char.codePointAt(0) ?? 0);
    return glyph === undefined ? undefined : face.advances[glyph];
  }, face.unitsPerEm);
  const sizeAdjust = own / sampleWidth((char) => ARIAL.advances.get(char), ARIAL.unitsPerEm);
  const em = face.unitsPerEm * sizeAdjust;
  return {
    sizeAdjust,
    ascent: face.ascender / em,
    descent: -face.descender / em,
    lineGap: face.lineGap / em,
  };
}

const percent = (x: number) => `${num(Math.round(x * 10_000) / 100)}%`;

const fontFace = (lines: readonly string[]) => [
  "@font-face {",
  ...lines.map((l) => `  ${l};`),
  "}",
];

/** Each bundled face, then each family's metric-matched fallback face. */
export function fontFaces(fonts: readonly WebFont[]): string {
  return fonts
    .flatMap((bundle) => {
      const m = fallbackMetrics(bundle.regular);
      return [
        ...bundle.faces.map((face) =>
          fontFace([
            `font-family: ${JSON.stringify(bundle.family)}`,
            `src: url(${JSON.stringify(face.url)}) format("woff2")`,
            `font-weight: ${typeof face.weight === "number" ? num(face.weight) : face.weight.map(num).join(" ")}`,
            "font-style: normal",
            "font-display: swap",
          ]),
        ),
        fontFace([
          `font-family: ${JSON.stringify(fallbackFamily(bundle.family))}`,
          `src: ${FALLBACK_LOCAL.map((name) => `local(${JSON.stringify(name)})`).join(", ")}`,
          `size-adjust: ${percent(m.sizeAdjust)}`,
          `ascent-override: ${percent(m.ascent)}`,
          `descent-override: ${percent(m.descent)}`,
          `line-gap-override: ${percent(m.lineGap)}`,
        ]),
      ];
    })
    .map((lines) => lines.join("\n"))
    .join("\n\n");
}

/** A family list as the web draws it: a bundled family followed by its fallback face and tail. */
export function webStack(names: readonly string[], bundled: ReadonlySet<string>): string[] {
  return [
    ...new Set(names.flatMap((n) => (bundled.has(n) ? [n, fallbackFamily(n), ...SANS_TAIL] : [n]))),
  ];
}

/** Each permutation with its families, typographies' included, as the web draws them. */
function withWebStacks<P extends { tokens: ReadonlyMap<string, Token> }>(
  permutations: readonly P[],
  fonts: readonly WebFont[],
): P[] {
  const bundled = new Set(fonts.map((f) => f.family));
  const stack = (v: Value): Value => {
    if (v.type === "fontFamily") return { ...v, value: webStack(v.value, bundled) };
    if (v.type === "typography") {
      return { ...v, value: { ...v.value, fontFamily: webStack(v.value.fontFamily, bundled) } };
    }
    return v;
  };
  return permutations.map((p) => ({
    ...p,
    tokens: new Map(
      [...p.tokens].map(([path, t]) => [path, { ...t, resolved: stack(t.resolved) }]),
    ),
  }));
}

/**
 * The stylesheet: the app's tokens as custom properties on `:root`, a colour that differs by
 * scheme as `light-dark()`, and each mode's changes in a media block; then each terminal set's
 * tokens under `[data-terminal="<set>"]`, whatever the page's scheme. Primitives are inlined.
 * Throws when a permutation resolves to something the stylesheet wouldn't draw.
 */
export function css(
  r: Resolver,
  permutations: readonly { choice: Choice; tokens: ReadonlyMap<string, Token> }[],
  fonts: readonly WebFont[] = [],
): string {
  const byChoice = new Map(
    withWebStacks(permutations, fonts).map((p) => [key(p.choice), p.tokens]),
  );
  const at: Lookup = (choice) => {
    const tokens = byChoice.get(key(choice));
    if (tokens === undefined) throw new Error(`no permutation ${key(choice)}`);
    return tokens;
  };
  const base = BLOCKS[0];
  const paths = [...at(base.choice("light")).values()]
    .filter((t) => t.from !== PRIMITIVES && !t.path.startsWith(TERMINAL))
    .map((t) => t.path);
  const drawn = BLOCKS.map(({ media, choice }) => {
    const [light, dark] = [at(choice("light")), at(choice("dark"))];
    const lines = paths.flatMap((path) => {
      const [l, d] = [light.get(path), dark.get(path)];
      if (l === undefined || d === undefined)
        throw new Error(`${path} is missing from a permutation`);
      const onDark = cssProperties(path, d.resolved);
      return cssProperties(path, l.resolved).map((p, i) => ({
        key: path + p.suffix,
        name: l.name + p.suffix,
        value: declaration(path, l, p.value, onDark[i]?.value ?? ""),
      }));
    });
    return { media, lines };
  });
  const values = new Map((drawn[0]?.lines ?? []).map((l) => [l.key, l.value]));
  const blocks = drawn.map((b, i) =>
    i === 0 ? b : { ...b, lines: b.lines.filter((l) => values.get(l.key) !== l.value) },
  );
  checkCascade(r, at, paths, blocks);

  const out = [
    "/* Generated by `make tokens` from design/tokens/: edit those files, not this one. */",
    ...(fonts.length === 0 ? [] : [fontFaces(fonts), ""]),
    ":root {",
    "  color-scheme: light dark;",
    decls(blocks[0]?.lines ?? [], "  "),
    "}",
    "",
    ':root[data-theme="light"] {',
    "  color-scheme: light;",
    "}",
    "",
    ':root[data-theme="dark"] {',
    "  color-scheme: dark;",
    "}",
  ];
  for (const { media, lines } of blocks.slice(1)) {
    if (lines.length === 0) continue;
    out.push("", `@media ${media ?? ""} {`, "  :root {", decls(lines, "    "), "  }", "}");
  }
  for (const set of MODIFIERS.terminal) {
    const lines = [...at(page("light", { terminal: set })).values()]
      .filter((t) => t.path.startsWith(TERMINAL))
      .map((t) => ({ name: t.name, value: cssValue(t.path, t.resolved) }));
    out.push("", `[data-terminal="${set}"] {`, `  color-scheme: ${set};`, decls(lines, "  "), "}");
  }
  return `${out.join("\n")}\n`;
}

/**
 * Every permutation the stylesheet can be under, drawn as the browser would cascade the blocks,
 * against what the source resolves it to. A token two modes both change, or a mode that changes
 * a token by scheme in a way its block can't hold, fails here rather than drawing wrong.
 */
function checkCascade(
  r: Resolver,
  at: Lookup,
  paths: readonly string[],
  blocks: readonly {
    media: string | undefined;
    lines: readonly { key: string; value: string }[];
  }[],
): void {
  const problems: string[] = [];
  for (const theme of MODIFIERS.theme) {
    const scheme = schemeOf(theme);
    for (const input of MODIFIERS.input) {
      for (const motion of MODIFIERS.motion) {
        const choice = page(scheme, { theme, input, motion });
        const applies = [
          true,
          theme.endsWith("more-contrast"),
          input === "coarse",
          motion === "reduced",
        ];
        const tokens = at(choice);
        for (const path of paths) {
          const t = tokens.get(path);
          const wanted =
            t === undefined ? [{ suffix: "", value: undefined }] : cssProperties(path, t.resolved);
          for (const { suffix, value: want } of wanted) {
            let value: string | undefined;
            blocks.forEach((b, i) => {
              if (applies[i] !== true) return;
              const hit = b.lines.find((l) => l.key === path + suffix)?.value;
              if (hit !== undefined) value = hit;
            });
            const drawn = schemeSide(value ?? "", scheme);
            if (drawn !== want) {
              problems.push(
                `${path + suffix} under ${key(choice)} resolves to ${want}, but the CSS draws ${drawn}`,
              );
            }
          }
        }
      }
    }
  }
  if (r.modifiers.size === 0) problems.push("the resolver has no modifiers");
  if (problems.length > 0) throw new Error(problems.join("\n"));
}

/** One side of a `light-dark(a, b)` the emitter wrote, or the value itself. */
function schemeSide(value: string, scheme: Scheme): string {
  const m = /^light-dark\((oklch\([^)]*\)), (oklch\([^)]*\))\)$/.exec(value);
  if (m === null) return value;
  return (scheme === "light" ? m[1] : m[2]) ?? "";
}

export interface ResolvedColour {
  readonly l: number;
  readonly c: number;
  readonly h: number;
  readonly alpha?: number;
  readonly hex: string;
}

const resolvedColour = ({ components: [l, c, h], alpha, hex }: Colour): ResolvedColour => ({
  l,
  c,
  h,
  ...(alpha === undefined ? {} : { alpha }),
  hex: hex ?? "",
});

type Permutations = readonly { choice: Choice; tokens: ReadonlyMap<string, Token> }[];

/** One permutation's tokens, or throws when there is none of that choice. */
function permutation(permutations: Permutations, want: Choice): ReadonlyMap<string, Token> {
  const p = permutations.find((x) => key(x.choice) === key(want));
  if (p === undefined) throw new Error(`no permutation ${key(want)}`);
  return p.tokens;
}

/** The app's (or the terminal's) colours of one permutation, by platform name. */
const pick = (tokens: ReadonlyMap<string, Token>, terminal: boolean) =>
  Object.fromEntries(
    [...tokens.values()]
      .filter((t) => t.from !== PRIMITIVES && t.path.startsWith(TERMINAL) === terminal)
      .flatMap((t) =>
        t.resolved.type === "color" ? [[t.name, resolvedColour(t.resolved.value)]] : [],
      ),
  );

/**
 * The resolved colours, by platform name: the app's under each `theme` context, and the
 * terminal's under each `terminal` context. Primitives are left out, as in the CSS.
 */
export function colours(
  permutations: readonly { choice: Choice; tokens: ReadonlyMap<string, Token> }[],
): {
  theme: Record<string, Record<string, ResolvedColour>>;
  terminal: Record<string, Record<string, ResolvedColour>>;
} {
  const find = (want: Choice) => permutation(permutations, want);
  const rest = { input: "fine", motion: "full" };
  return {
    theme: Object.fromEntries(
      MODIFIERS.theme.map((theme) => [
        theme,
        pick(find({ ...rest, theme, terminal: PAGE_TERMINAL }), false),
      ]),
    ),
    terminal: Object.fromEntries(
      MODIFIERS.terminal.map((terminal) => [
        terminal,
        pick(find({ ...rest, theme: "light", terminal }), true),
      ]),
    ),
  };
}

/** A primitive colour's name, as the gallery prints it: `neutral.12`. */
const primitiveName = (path: string) => path.replace(/^color\./, "");

/** The primitive each of a permutation's colours ends at, by platform name: none for an own value. */
const steps = (tokens: ReadonlyMap<string, Token>, terminal: boolean) =>
  Object.fromEntries(
    [...tokens.values()]
      .filter((t) => t.from !== PRIMITIVES && t.path.startsWith(TERMINAL) === terminal)
      .filter((t) => t.resolved.type === "color")
      .flatMap(({ name, aliasOf }) =>
        aliasOf !== undefined && tokens.get(aliasOf)?.from === PRIMITIVES
          ? [[name, primitiveName(aliasOf)]]
          : [],
      ),
  );

/**
 * What the gallery draws of the primitives, which no other output names: each one's colour, and
 * the one each of the app's colours ends at in each scheme, and each of the terminal's in each set.
 */
export function primitives(permutations: Permutations): {
  colours: Record<string, { css: string; hex: string }>;
  theme: Record<string, Record<string, string>>;
  terminal: Record<string, Record<string, string>>;
} {
  const at = (scheme: Scheme, change: Choice = {}) =>
    permutation(permutations, page(scheme, change));
  return {
    colours: Object.fromEntries(
      [...at("light").values()].flatMap(({ from, path, resolved }) =>
        from === PRIMITIVES && resolved.type === "color"
          ? [[primitiveName(path), { css: oklch(resolved.value), hex: resolved.value.hex ?? "" }]]
          : [],
      ),
    ),
    theme: { light: steps(at("light"), false), dark: steps(at("dark"), false) },
    terminal: Object.fromEntries(
      MODIFIERS.terminal.map((set) => [set, steps(at("light", { terminal: set }), true)]),
    ),
  };
}

/**
 * A colour an `input` or `motion` context changes: the resolved colours hold only the fine,
 * full-motion permutations, so code reading them would never see it.
 */
export function modeColourProblems(
  permutations: readonly { choice: Choice; tokens: ReadonlyMap<string, Token> }[],
): string[] {
  const unseen = ["input:", "motion:"];
  return [
    ...new Set(
      permutations.flatMap((p) =>
        [...p.tokens.values()]
          .filter((t) => t.resolved.type === "color" && unseen.some((m) => t.from.startsWith(m)))
          .map((t) => `${t.path}: ${t.from} changes a colour, and only a theme context may`),
      ),
    ),
  ];
}

/** Problems with where the terminal's colours are defined: only by the `terminal` modifier. */
export function terminalProblems(
  permutations: readonly { choice: Choice; tokens: ReadonlyMap<string, Token> }[],
): string[] {
  return [
    ...new Set(
      permutations.flatMap((p) =>
        [...p.tokens.values()]
          .filter((t) => t.path.startsWith(TERMINAL) !== t.from.startsWith("terminal:"))
          .map((t) =>
            t.path.startsWith(TERMINAL)
              ? `${t.path}: the terminal's colours come only from the terminal sets, not ${t.from}`
              : `${t.path}: a terminal set defines only color.terminal.*`,
          ),
      ),
    ),
  ];
}

/**
 * A terminal token that resolves differently under some `theme`, `input` or `motion` context: a
 * `[data-terminal]` scope holds one value per set, and the page's scheme must not reach the
 * terminal. A mode that overrides a primitive a terminal set aliases is the way this happens.
 */
export function terminalSchemeProblems(
  permutations: readonly { choice: Choice; tokens: ReadonlyMap<string, Token> }[],
): string[] {
  const first = new Map<string, string>();
  const problems = new Set<string>();
  for (const p of permutations) {
    for (const t of p.tokens.values()) {
      if (!t.path.startsWith(TERMINAL)) continue;
      const at = `${t.path} in the ${p.choice["terminal"] ?? ""} set`;
      const value = cssValue(t.path, t.resolved);
      const seen = first.get(at);
      if (seen === undefined) first.set(at, value);
      else if (seen !== value) {
        problems.add(
          `${at}: differs by the page's modes (${seen}, ${value}), and the terminal can't`,
        );
      }
    }
  }
  return [...problems];
}
