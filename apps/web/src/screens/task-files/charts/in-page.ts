import { GONE, type Ours, type OwnLink, allIn } from "../framed.ts";
import { leastSize } from "./charts.ts";
import { aroundLine } from "./said.ts";

/** A chart a page has as text, as the app drew it: a picture a press on which goes to `href`, or why there is none. */
export type ChartInPage =
  | {
      readonly src: string;
      readonly width: number;
      readonly height: number;
      /** What the picture says in words. */
      readonly says: string;
      readonly href: string;
    }
  | { readonly why: string; readonly line: number | null };

/** What of a page is a chart. */
export const CHART = "pre.mermaid";

/** `rules` alone, whatever the page's styles say of such an element. */
const styled = (...rules: string[]) =>
  ["all: unset", ...rules].map((rule) => `${rule} !important`).join("; ");

/** A scheme that styles name; a question for the one of the device names none. */
const SCHEME = /(?<![\w-])color-scheme\s*:/i;

/**
 * Whether `page` says which schemes it is made for. One that doesn't is drawn as a light one, but Chromium
 * would show a picture in it in the scheme of what is around the frame.
 */
const namesScheme = (page: Document): boolean =>
  allIn(page, "meta").some((one) => one.getAttribute("name")?.toLowerCase() === "color-scheme") ||
  allIn(page, "style").some((style) => SCHEME.test(style.textContent)) ||
  allIn(page, "[style]").some((one) =>
    SCHEME.test(Element.prototype.getAttribute.call(one, "style") ?? ""),
  );

/** Gives `element`, which is new, these `attributes` and what is `within` it. */
function make(
  element: Element,
  attributes: Readonly<Record<string, string>>,
  ...within: readonly (Node | string)[]
): Element {
  for (const [key, value] of Object.entries(attributes)) element.setAttribute(key, value);
  element.append(...within);
  return element;
}

/** What marks an element as a decision, or as an option of one. */
const MARKED = "[data-decision], [data-option]";

/** What the chart `asks` is written as. A break of a line in it is one of the chart's own, as mermaid has it. */
function writtenIn(asks: Element): string {
  const written = document.implementation.createHTMLDocument("").importNode(asks, true);
  for (const gone of written.querySelectorAll(GONE)) gone.remove();
  for (const br of written.querySelectorAll("br")) br.replaceWith("<br/>");
  return written.textContent;
}

/** The picture of a chart, which a press shows large, with its `text` folded under it. */
function figureOf(
  own: Document,
  chart: Extract<ChartInPage, { readonly src: string }>,
  text: string,
  scheme: readonly string[],
): Element {
  const { src, width, height, says, href } = chart;
  const image = make(own.createElement("img"), {
    src,
    alt: says,
    width: String(width),
    height: String(height),
    style: styled("display: block", "inline-size: 100%", "block-size: auto", ...scheme),
  });
  const link = make(
    own.createElement("a"),
    {
      href,
      "aria-label": `Show it large: ${says}`,
      style: styled(
        "outline: revert",
        "display: block",
        `max-inline-size: ${width}px`,
        `min-inline-size: ${leastSize(width)}`,
        "cursor: zoom-in",
      ),
    },
    image,
  );
  return make(
    own.createElement("figure"),
    {
      // What the page's own styles put before or after its parts stays in its box, and takes no
      // click elsewhere.
      style: styled("display: block", "margin-block: 1em", "contain: paint"),
    },
    make(own.createElement("div"), { style: styled("display: block", "overflow-x: auto") }, link),
    make(
      own.createElement("details"),
      {},
      make(own.createElement("summary"), {}, "Show code"),
      make(own.createElement("pre"), {}, text),
    ),
  );
}

/**
 * The charts of a page, each a `<pre class="mermaid">` of it. `chartOf` is asked for each by its text, in
 * their order, and the page keeps the text of one it has nothing for. `links` are the addresses it may
 * give them. All that came with a chart is set as words, so none of it is read as elements.
 *
 * Their texts are read before anything of the app's is written into the page, and they are drawn after
 * its marks have found their places: a chart that asks for a decision, or is an option of one, keeps the
 * marks it was given.
 */
export function chartsIn(
  links: readonly OwnLink[],
  chartOf: (text: string) => ChartInPage | undefined,
): Ours {
  const into = (page: Document) => {
    const all = allIn(page, CHART).filter(
      (one) => !one.matches(`${CHART} ${CHART}`) && one.closest(GONE) === null,
    );
    const scheme = all.length > 0 && !namesScheme(page) ? ["color-scheme: light"] : [];
    const found = all.map((asks) => {
      const text = writtenIn(asks);
      return { asks, text, chart: chartOf(text), held: [...asks.childNodes] };
    });
    return () => {
      let had = false;
      // What is new in the page is made in a document of the app's own.
      const own = document.implementation.createHTMLDocument("");
      for (const { asks, text, chart, held } of found) {
        if (chart === undefined) continue;
        had = true;
        /** Puts `parts` in place of what it came with, and leaves what the app wrote around that. */
        const hold = (...parts: readonly (Node | string)[]) => {
          const first = held.find((one) => one.parentNode === asks);
          if (first === undefined) asks.append(...parts);
          else first.before(...parts);
          for (const one of held) one.remove();
        };
        if ("why" in chart) {
          const { before, line, after } = aroundLine(text, chart.line);
          const marked = line === "" ? [] : [make(own.createElement("mark"), {}, line)];
          hold(before, ...marked, after);
          asks.before(make(own.createElement("p"), {}, chart.why));
          continue;
        }
        const figure = figureOf(own, chart, text, scheme);
        // The ring of an option laid out by its items stands in the first of them.
        const came = new Set<Node>(held);
        if (asks.matches(MARKED) || [...asks.childNodes].some((one) => !came.has(one))) {
          hold(figure);
          continue;
        }
        if (asks.id !== "") figure.id = asks.id;
        asks.replaceWith(figure);
      }
      return had;
    };
  };
  return { style: "", links, into };
}
