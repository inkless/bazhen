import { CHART } from "./charts/in-page.ts";
import { allIn } from "./framed.ts";

/**
 * How much of an option takes a press: "whole", all of it; "ring", its ring alone, though all of it
 * shows that it is picked; "alone", its ring, which shows it too.
 */
export type Cover = "whole" | "ring" | "alone";

/** What a page's own style has of its options. */
export interface Covering {
  /** By where its ring stands: `start` is the option, or something in it. */
  readonly of: (option: Element, start: Element) => Cover;
  /** Whether what `option` holds is laid out one by one, so that a ring among it would move the rest. */
  readonly hasItems: (option: Element) => boolean;
}

/**
 * What is used by a press or scrolled by itself, with no script: a chart too, which the app draws later.
 * A picture or a link of the page's is lifted.
 */
const USED = `details, summary, textarea, ${CHART}`;

/** The most read of a page's style, in characters, what stands in for a rule's own selector included. */
const MOST_STYLE = 300_000;
/** How deep a rule stands in others. */
const DEEPEST = 32;
/** How long the elements it is of are looked for. */
const MOST_MS = 100;

/** What is asked of a declaration: whether by it an element scrolls, and so on. */
type Says = (style: CSSStyleDeclaration) => boolean;

const OVERFLOWS = ["", "-x", "-y", "-block", "-inline"].map((way) => `overflow${way}`);
const PLACED = /^(?:relative|absolute|fixed|(?:-webkit-)?sticky)$/;

const scrolls: Says = (style) =>
  OVERFLOWS.some((name) => /auto|scroll|var\(/.test(style.getPropertyValue(name)));
const isPlaced: Says = (style) => PLACED.test(style.getPropertyValue("position"));
/** It may have no place of its own for what stands in it. */
const isFlat: Says = (style) => {
  const position = style.getPropertyValue("position");
  const isTaken = position !== "" && !PLACED.test(position);
  const isAllTaken = style.getPropertyValue("all") !== "";
  return isTaken || isAllTaken || /contents|var\(/.test(style.getPropertyValue("display"));
};
const hasItems: Says = (style) => /contents|grid/.test(style.getPropertyValue("display"));

type Rule = { readonly selector: string; readonly style: CSSStyleDeclaration };

/** Thrown where a page has more style than is read. */
class TooMuch extends Error {}

/** All that `page` styles itself by, each rule by a selector that stands for itself, and each element's own. */
function styleOf(page: Document) {
  let left = MOST_STYLE;
  const take = (text: string) => {
    left -= text.length;
    if (left < 0) throw new TooMuch();
    return text;
  };
  const rules: Rule[] = [];
  const read = (all: CSSRuleList, within: string | null, depth: number) => {
    if (depth > DEEPEST) throw new TooMuch();
    for (const rule of all) {
      let selector = within;
      if (rule instanceof CSSStyleRule) {
        const own = rule.selectorText;
        const times = own.split("&").length - 1;
        // Each level may double it, so its length is taken before it is made.
        if (times * (within?.length ?? 0) > left) throw new TooMuch();
        if (within === null) selector = own;
        else if (times > 0) selector = own.replaceAll("&", `:is(${within})`);
        else selector = `:is(${within}) ${own}`;
        rules.push({ selector: take(selector), style: rule.style });
      } else if (within !== null && "style" in rule && rule.style instanceof CSSStyleDeclaration) {
        // What a rule says in a condition, or after another rule in it.
        rules.push({ selector: take(within), style: rule.style });
      }
      if (rule instanceof CSSStyleRule || rule instanceof CSSGroupingRule) {
        // Not every browser has a rule in another yet.
        const inner: CSSRuleList | undefined = rule.cssRules;
        if (inner !== undefined) read(inner, selector, depth + 1);
      }
    }
  };
  const text = take(
    allIn(page, "style")
      .map((one) => one.textContent)
      .join("\n"),
  );
  // What it is of there goes by where it stands, which no selector here says.
  if (/@scope/i.test(text)) throw new TooMuch();
  const sheet = new CSSStyleSheet();
  sheet.replaceSync(text);
  read(sheet.cssRules, null, 0);
  const own = allIn(page, "[style]").map((element) => {
    const { style } = document.createElement("i");
    style.cssText = take(element.getAttribute("style") ?? "");
    return { element, style };
  });
  return { rules, own };
}

/** The elements of `page` that something of each of `asked` is said of, in their order. */
function saidIn(page: Document, asked: readonly Says[]): readonly ReadonlySet<Element>[] {
  const { rules, own } = styleOf(page);
  const until = performance.now() + MOST_MS;
  return asked.map((says) => {
    const found = new Set(own.flatMap(({ element, style }) => (says(style) ? [element] : [])));
    for (const { selector, style } of rules) {
      if (!says(style)) continue;
      // What an element holds takes long to look through for each.
      if (performance.now() > until || selector.includes(":has(")) throw new TooMuch();
      for (const one of allIn(page, selector)) found.add(one);
    }
    return found;
  });
}

const NOT_KNOWN: Covering = { of: () => "alone", hasItems: () => false };

/**
 * Reads what of `page` a press on an option would be in the way of, by its style as it is written: it
 * isn't drawn yet, and once it is the app can't look into it. A rule that may never apply counts too,
 * as a ring to press is always right, and a cover isn't.
 */
export function coveringIn(page: Document): Covering {
  let said: readonly ReadonlySet<Element>[];
  try {
    said = saidIn(page, [scrolls, isFlat, hasItems, isPlaced]);
  } catch {
    // Too much, or a selector that only a style may have.
    return NOT_KNOWN;
  }
  const [scrolled, flat, laidOut, placed] = said;
  /** The options that something in them is used in. */
  const used = new Set<Element>();
  const usedIn = (from: Element | null) => {
    let option = from?.closest("[data-option]") ?? null;
    while (option !== null && !used.has(option)) {
      used.add(option);
      option = option.parentElement?.closest("[data-option]") ?? null;
    }
  };
  for (const one of allIn(page, USED)) usedIn(one);
  // One that scrolls itself does under a cover too, which is in it.
  for (const one of scrolled ?? []) usedIn(one.parentElement);
  return {
    of: (option, start) => {
      if (flat?.has(option) === true) return "alone";
      // A cover is of the nearest that has a place of its own.
      for (let at: Element | null = start; at !== null && at !== option; at = at.parentElement) {
        if (placed?.has(at) === true) return "alone";
      }
      return used.has(option) ? "ring" : "whole";
    },
    hasItems: (option) => laidOut?.has(option) === true,
  };
}
