const words = (all: string): ReadonlySet<string> => new Set(all.split(" "));

/** What a chart's picture is made of: nothing that loads, runs, moves, blurs or draws another again. */
const ELEMENTS = words(
  "svg g path rect circle ellipse line polyline polygon text tspan title desc defs linearGradient stop",
);
const ATTRIBUTES = words(
  "xmlns viewBox width height preserveAspectRatio class id role aria-roledescription " +
    "aria-labelledby aria-describedby aria-label aria-hidden data-id data-ast data-mermaid-version " +
    "data-p data-color-id data-venn-sets data-step style transform x y x1 y1 x2 y2 cx cy r rx ry dx " +
    "dy d points fill fill-opacity fill-rule clip-rule stroke stroke-width stroke-dasharray " +
    "stroke-dashoffset stroke-linecap stroke-linejoin stroke-miterlimit stroke-opacity opacity color " +
    "font-family font-size font-weight font-style text-anchor dominant-baseline text-decoration " +
    "letter-spacing xml:space offset stop-color stop-opacity gradientUnits cursor",
);

/** One tag with every value in double quotes, or the words between two: XML of no other form is read. */
const PIECE = /<(\/?)([A-Za-z]+)((?:[ \t\n\r]+[A-Za-z][\w:-]*="[^"<]*")*)[ \t\n\r]*(\/?)>|[^<]+/y;
const ATTRIBUTE = /([\w:-]+)="([^"]*)"/g;
/**
 * What no XML may hold: a control character, half of one or none at all, and an `&` of nothing it
 * knows. `&#9;` is how mermaid writes a tab in a label.
 */
const NOT_XML =
  /(?![\t\n\r\u0080-\u009f])\p{Cc}|[\p{Cs}\ufffe\uffff]|&(?!(?:amp|lt|gt|quot|apos|#9);)|\]\]>/u;
const STYLE = /^(?:max-width:\d+(?:\.\d+)?px|mix-blend-mode:[a-z-]+)?;?$/;
/** A colour of the picture's own, the one address a value may be. */
const OWN_COLOUR = /^url\(#[\w-]+\)$/;
/** Nothing is made smaller, which would make what is drawn in it shorter than it says. */
const MOVES = /^(?:(?:translate|rotate)\([-\d.,\s]*\)\s*)+$/;
/** A line of shorter dashes is millions of them, which a browser may draw one by one. */
const SHORTEST_DASH = 0.5;
/** One letter of so many characters takes a browser seconds, where a word as long takes it none. */
const ENDLESS_LETTER = /(?:[^\u200d]?\u200d|\p{M}){30}/u;
/**
 * The most parts of a picture, and of those the most dashed and the most filled with a gradient.
 * The largest charts have about 6,500 and 700, and a browser takes under a second for as many as these.
 */
const MOST = { parts: 10_000, dashed: 1_000, shaded: 500 };

const hasLongDashes = (dashes: string) =>
  dashes === "none" ||
  dashes.split(/[\s,]+/).every((dash) => dash === "0" || Number(dash) >= SHORTEST_DASH);

function isPlainValue(name: string, value: string): boolean {
  if (!ATTRIBUTES.has(name)) return false;
  if (name === "xmlns") return value === "http://www.w3.org/2000/svg";
  if (name === "style") return STYLE.test(value);
  if (name === "cursor") return value === "pointer";
  if (name === "transform") return MOVES.test(value);
  if (name === "stroke-dasharray") return hasLongDashes(value);
  if (name === "fill" || name === "stroke")
    return OWN_COLOUR.test(value) || !/[(\\&]/.test(value.replace(/^(?:rgb|hsl)a?\(/, ""));
  return true;
}

type Attributes = readonly (readonly [name: string, value: string])[];

const attributesOf = (written = ""): Attributes =>
  [...written.matchAll(ATTRIBUTE)].map(([, name = "", value = ""]) => [name, value]);

/**
 * Whether `svg` is one picture of the parts mermaid draws a chart of, whole and well formed. It is
 * asked of a worker's answer as if the library were someone else's, so that nothing in it loads, runs
 * or leads elsewhere. It says little of how long a browser takes to draw it.
 */
export function isPlain(svg: string): boolean {
  if (!svg.startsWith("<svg ") || !svg.endsWith("</svg>") || NOT_XML.test(svg)) return false;
  if (ENDLESS_LETTER.test(svg)) return false;
  const open: string[] = [];
  const count = { parts: 0, dashed: 0, shaded: 0 };
  PIECE.lastIndex = 0;
  while (PIECE.lastIndex < svg.length) {
    // Past its end, once the first tag is closed, there is nothing more to read.
    if (PIECE.lastIndex > 0 && open.length === 0) return false;
    const piece = PIECE.exec(svg);
    if (piece === null) return false;
    const [, closes, element, written, isWhole] = piece;
    if (element === undefined) continue;
    const attributes = attributesOf(written);
    if (closes === "/") {
      if (open.pop() !== element || attributes.length > 0 || isWhole === "/") return false;
      continue;
    }
    if (!ELEMENTS.has(element) || (element === "svg" && open.length > 0)) return false;
    if (new Set(attributes.map(([name]) => name)).size < attributes.length) return false;
    if (!attributes.every(([name, value]) => isPlainValue(name, value))) return false;
    count.parts += 1;
    for (const [name, value] of attributes) {
      if (name === "stroke-dasharray" && value !== "none") count.dashed += 1;
      if (OWN_COLOUR.test(value)) count.shaded += 1;
    }
    if (count.parts > MOST.parts || count.dashed > MOST.dashed || count.shaded > MOST.shaded) {
      return false;
    }
    if (isWhole !== "/") open.push(element);
  }
  return open.length === 0;
}

/** The first tag of `svg`, a plain one, taken apart as the check reads it, and all that follows it. */
export function firstTag(svg: string): { attributes: Attributes; rest: string } {
  PIECE.lastIndex = 0;
  const [tag = "", , , written] = PIECE.exec(svg) ?? [];
  return { attributes: attributesOf(written), rest: svg.slice(tag.length) };
}
