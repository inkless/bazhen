import { firstTag } from "./plain.ts";

/** The room left around a chart, so that its lines don't touch the picture's edge. */
const EDGE = 12;
/** How far its ground goes on past that edge, which a browser may round to let white through. */
const PAST = 9;

interface Drawn {
  readonly light: string;
  readonly dark: string;
  readonly width: number;
  readonly height: number;
}

/** A chart's one picture, and its size. */
export interface Picture {
  readonly svg: string;
  readonly width: number;
  readonly height: number;
}

/** What a chart's first tag says of its size and place, which are given anew. */
const OF_ITS_PLACE: ReadonlySet<string> = new Set(["width", "height", "style", "x", "y"]);

/** `svg` at its place in another. Its first tag is written anew, never edited: only so is it as checked. */
function placed(svg: string, width: number, height: number): string {
  const { attributes, rest } = firstTag(svg);
  const kept = attributes
    .filter(([name]) => !OF_ITS_PLACE.has(name))
    .map(([name, value]) => ` ${name}="${value}"`)
    .join("");
  return `<svg x="${EDGE}" y="${EDGE}" width="${width}" height="${height}"${kept}>${rest}`;
}

/**
 * One picture of a chart in both schemes, which shows the one of where it stands: a switch of theme
 * draws nothing again. Both must be plain. Each lies on its ground, as a web page's own may be any colour.
 */
export function pictureOf(
  drawn: Drawn,
  grounds: { readonly light: string; readonly dark: string },
): Picture {
  const [width, height] = [drawn.width + 2 * EDGE, drawn.height + 2 * EDGE];
  const side = (scheme: "light" | "dark") =>
    `<g class="${scheme}"><rect x="-${PAST}" y="-${PAST}" width="${width + 2 * PAST}" ` +
    `height="${height + 2 * PAST}" fill="${grounds[scheme]}"/>` +
    `${placed(drawn[scheme], drawn.width, drawn.height)}</g>`;
  const svg =
    `<svg xmlns="http://www.w3.org/2000/svg" width="${width}" height="${height}" ` +
    `viewBox="0 0 ${width} ${height}"><style>.dark{display:none}` +
    `@media(prefers-color-scheme:dark){.dark{display:inline}.light{display:none}}</style>` +
    `${side("light")}${side("dark")}</svg>`;
  return { svg, width, height };
}
