import type { Colours } from "@bazhen/protocol/web";
import type { Resolved } from "@bazhen/web-ui/terminal-values.ts";
import type { Scheme } from "@bazhen/web-ui/token-sheet.ts";
import type { Look } from "./drawing-says.ts";

/** The colour a token has, by the token's name without `--color-`. */
type Named = (token: string) => string;

/** What a chart is drawn in, for each scheme, and the ground its picture lies on. */
export interface Looks {
  readonly light: Look;
  readonly dark: Look;
  readonly grounds: { readonly light: string; readonly dark: string };
}

/** The colours of a chart's own parts that are told apart by colour, as a pie's are, in turn. */
const SERIES = [
  "tone-accent-fg",
  "tone-positive-fg",
  "tone-caution-fg",
  "role-purple",
  "role-pink",
  "tone-attention-fg",
  "role-cyan",
  "text-muted",
];

/** The page's tokens by mermaid's names for a chart's parts. */
const PARTS: Readonly<Record<string, readonly string[]>> = {
  bg: [
    "background",
    "edgeLabelBackground",
    "sequenceNumberColor",
    "pieStrokeColor",
    "pieOuterStrokeColor",
  ],
  surface: ["tertiaryColor", "clusterBkg", "labelBoxBkgColor"],
  "surface-raised": ["primaryColor", "mainBkg", "actorBkg"],
  border: ["clusterBorder"],
  "border-strong": [
    "nodeBorder",
    "primaryBorderColor",
    "noteBorderColor",
    "actorBorder",
    "labelBoxBorderColor",
    "activationBorderColor",
  ],
  text: [
    "primaryTextColor",
    "textColor",
    "titleColor",
    "noteTextColor",
    "actorTextColor",
    "signalTextColor",
    "labelTextColor",
    "loopTextColor",
  ],
  "text-muted": ["lineColor", "signalColor"],
  "tone-accent-subtle": ["secondaryColor", "activationBkgColor"],
  "tone-caution-subtle": ["noteBkgColor"],
};

/** What mermaid is told of the page's colours in one scheme. */
export function lookOf(colour: Named, isDark: boolean): Look {
  const parts = Object.entries(PARTS).flatMap(([token, names]) => {
    const drawnIn = colour(token);
    return names.map((name) => [name, drawnIn] as const);
  });
  return {
    ...Object.fromEntries(parts),
    darkMode: isDark,
    seriesColorArray: SERIES.map(colour).join(","),
  };
}

/**
 * What charts are drawn in on a page of the theme `colours`, in both schemes: a chart is drawn in both
 * at once, and shows the one of the page. A build settles the page's own tokens for one scheme, so
 * they are read from the table they are made of, which only a page with a chart loads.
 */
export async function looksOf(colours: Colours, moreContrast: boolean): Promise<Looks> {
  const { themeColours } = await import("@bazhen/web-ui/token-values.ts");
  const inScheme = (scheme: Scheme) => {
    const all = new Map<string, Resolved>(themeColours(scheme, moreContrast, colours));
    const colour: Named = (token) => all.get(`color-${token}`)?.hex ?? "";
    return { look: lookOf(colour, scheme === "dark"), ground: colour("bg") };
  };
  const [light, dark] = [inScheme("light"), inScheme("dark")];
  return {
    light: light.look,
    dark: dark.look,
    grounds: { light: light.ground, dark: dark.ground },
  };
}
