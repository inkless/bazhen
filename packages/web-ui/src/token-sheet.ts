/** Colour maths over the tokens, and a reader of stylesheets for the semantic-only check. */

export type Oklch = {
  readonly l: number;
  readonly c: number;
  readonly h: number;
  /** Below 1 for a translucent colour, whose look depends on what is under it. */
  readonly alpha?: number;
};
export type Scheme = "light" | "dark";

export interface Declaration {
  readonly property: string;
  readonly value: string;
  /** The preludes of the blocks it sits in, outermost first: `["@media (…)", ":root"]`. */
  readonly within: readonly string[];
  readonly line: number;
}

/**
 * Every declaration in a stylesheet, with the blocks around it. Enough CSS for the token files
 * and the screens' stylesheets: comments, nested blocks, and selectors and values over several
 * lines; strings are not looked into.
 */
export function cssDeclarations(css: string): Declaration[] {
  const text = css.replace(/\/\*[\s\S]*?\*\//g, (c) => c.replace(/[^\n]/g, " "));
  const found: Declaration[] = [];
  const within: string[] = [];
  let start = 0;
  const lineAt = (i: number) => text.slice(0, i).split("\n").length;
  const take = (end: number) => {
    const raw = text.slice(start, end);
    const line = lineAt(start + raw.length - raw.trimStart().length);
    start = end + 1;
    return { body: raw.trim(), line };
  };
  for (let i = 0; i < text.length; i++) {
    const c = text[i];
    if (c === "{") within.push(take(i).body.replace(/\s+/g, " "));
    else if (c === ";" || c === "}") {
      const { body, line } = take(i);
      const colon = body.indexOf(":");
      if (body !== "" && colon > 0 && within.length > 0) {
        found.push({
          property: body.slice(0, colon).trim(),
          value: body.slice(colon + 1).trim(),
          within: [...within],
          line,
        });
      }
      if (c === "}") within.pop();
    }
  }
  return found;
}

/** Linear sRGB through OKLab (Björn Ottosson's matrices), not clipped to the gamut. */
export function linearSrgb({ l, c, h }: Oklch): [number, number, number] {
  const a = c * Math.cos((h * Math.PI) / 180);
  const b = c * Math.sin((h * Math.PI) / 180);
  const [x = 0, y = 0, z = 0] = [
    l + 0.3963377774 * a + 0.2158037573 * b,
    l - 0.1055613458 * a - 0.0638541728 * b,
    l - 0.0894841775 * a - 1.291485548 * b,
  ].map((v) => v ** 3);
  return [
    4.0767416621 * x - 3.3077115913 * y + 0.2309699292 * z,
    -1.2684380046 * x + 2.6097574011 * y - 0.3413193965 * z,
    -0.0041960863 * x - 0.7034186147 * y + 1.707614701 * z,
  ];
}

/** One linear sRGB channel, clipped and gamma-encoded, as two hex digits. */
const hexChannel = (v: number) => {
  const c = Math.min(1, Math.max(0, v));
  const encoded = c <= 0.0031308 ? 12.92 * c : 1.055 * c ** (1 / 2.4) - 0.055;
  return Math.round(encoded * 255)
    .toString(16)
    .padStart(2, "0");
};

/** A semantic colour's name, as `make tokens` generates them: no primitive, and no typo. */
export type ThemeToken = keyof (typeof import(
  "./tokens.generated.json",
  { with: { type: "json" } }
))["theme"]["light"];

/** A terminal set's colour, as the generated stylesheet names it under `[data-terminal]`. */
export type TerminalToken = keyof (typeof import(
  "./tokens.generated.terminal.json",
  { with: { type: "json" } }
))["terminal"]["dark"];

/** The declarations a stylesheet makes at its root itself: in no media query, theme or rule. */
export const rootDeclarations = (css: string) =>
  cssDeclarations(css).filter((d) => d.within.length === 1 && d.within[0] === ":root");

/** Whether a custom property's name, past its `--`, has a token's shape: `space-2`, `z-toast`. */
const isTokenName = (name: string): name is SheetToken =>
  /^[a-z][a-z0-9]*(-[a-z0-9]+)*$/.test(name);

/**
 * The tokens of a category (`space` for `--space-2`, `--space-4` …) as a stylesheet declares them
 * at its root, once each and in order: what a story that draws every token of a category reads,
 * so its list can't drift from design/tokens/.
 */
export const sheetTokens = (css: string, category: string): SheetToken[] => [
  ...new Set(
    rootDeclarations(css)
      .map((d) => d.property.slice(2))
      .filter((name) => name.startsWith(`${category}-`))
      .filter(isTokenName),
  ),
];

/**
 * A token's name as read from the generated stylesheet by `sheetTokens`, so it names one that
 * exists.
 */
export type SheetToken = string & { readonly brand: "SheetToken" };

/**
 * A token as a CSS value, for code that draws every token by its name: the swatches and the token
 * stories.
 */
export const tokenVar = (name: ThemeToken | TerminalToken | SheetToken) => `var(--${name})`;

/** An opaque colour as `#rrggbb`, for what takes no CSS colour function, as xterm.js's theme. */
export const toHex = (colour: Oklch) => `#${linearSrgb(colour).map(hexChannel).join("")}`;

/** Inside sRGB, allowing for the three decimals the scales are written to. */
export const inSrgb = (colour: Oklch) =>
  linearSrgb(colour).every((v) => v >= -0.0005 && v <= 1.0005);

const luminance = (colour: Oklch) => {
  const [r, g, b] = linearSrgb(colour).map((v) => Math.min(1, Math.max(0, v)));
  return 0.2126 * (r ?? 0) + 0.7152 * (g ?? 0) + 0.0722 * (b ?? 0);
};

/**
 * WCAG 2.2's contrast ratio, 1 to 21, between two opaque colours. A translucent one is refused:
 * its ratio depends on what is under it, so a pair using one must be measured composited.
 */
export function contrast(a: Oklch, b: Oklch): number {
  if ((a.alpha ?? 1) < 1 || (b.alpha ?? 1) < 1) {
    throw new Error("contrast needs opaque colours; composite a translucent one over its backdrop");
  }
  const [hi = 0, lo = 0] = [luminance(a), luminance(b)].toSorted((x, y) => y - x);
  return (hi + 0.05) / (lo + 0.05);
}
