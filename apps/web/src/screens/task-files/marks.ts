import type { PageDecision } from "@bazhen/protocol/web";
import { coveringIn } from "./covering.ts";
import { type OwnLink, type Ours, allIn } from "./framed.ts";

/**
 * What a press on one of the app's links in a page is for: a decision, or an answer to it, as `shown`
 * there. The page may stand a while after its file asks something else.
 */
export type Press =
  | { readonly is: "decision"; readonly number: number; readonly shown: string }
  | {
      readonly is: "option";
      readonly number: number;
      readonly label: string;
      readonly shown: string;
    };

/** What of one decision is answered: the option picked, counted from 1, or "words" alone. */
export type Picked = number | "words";

/** The app's marks in one page. */
export interface Marks {
  readonly ours: Ours;
  /** What each of its links is for, by its address. */
  readonly presses: ReadonlyMap<string, Press>;
  /** The place in the page that shows what of a decision is answered; none is drawn, so none is moved to. */
  readonly placeOf: (number: number, pick: Picked | null) => string;
  /** The place that shows a decision as the one at hand, and the one that takes the page there too. */
  readonly handAt: (number: number, goes: boolean) => string;
}

/** What an element that asks for a decision can be headed by, and by which of its parts in a table or list. */
const HEADINGS = "h1, h2, h3, h4, h5, h6, summary, legend, figcaption";
const CELLS: Readonly<Record<string, string>> = {
  table: "caption, td, th",
  thead: "td, th",
  tbody: "td, th",
  tfoot: "td, th",
  tr: "td, th",
  ul: "li",
  ol: "li",
  dl: "dt, dd",
  details: "summary",
};

/** What can't hold a link that is one, or that shows: the link stands beside it. */
const CLOSED_TO_LINKS =
  "a, button, select, textarea, input, img, br, hr, wbr, area, svg, math, picture, video, audio, " +
  "canvas, meter, progress, style, title, xmp, noembed, noframes";

/** What an option's words may begin in. */
const BLOCKS = "h1, h2, h3, h4, h5, h6, p, div, header, section, article, dt, li";

const MARKED = "[data-decision], [data-option]";

/** Words as they compare: the daemon gives them with no line's end and nothing that doesn't show. */
const compared = (words: string) => words.replace(/[\p{C}\p{Z}\s]/gu, "");
/** An option's words as they compare, however it says what it means and that it is recommended. */
const optionWords = (words: string) => compared(words).replace(/:|\(recommended\)/gi, "");

/** The first of `parts` in `marked` that is of no other mark's. */
function ownIn(marked: Element, parts: string): Element | undefined {
  return [...marked.querySelectorAll(parts)].find((part) => part.closest(MARKED) === marked);
}

/** Where the words of `option` begin. */
function startOf(option: Element): Element {
  const cells = CELLS[option.localName];
  let place = (cells === undefined ? undefined : ownIn(option, cells)) ?? option;
  for (;;) {
    const first = place.firstElementChild;
    const isFirst = (first?.previousSibling?.textContent ?? "").trim() === "";
    if (first?.matches(BLOCKS) !== true || first.matches(MARKED) || !isFirst) return place;
    place = first;
  }
}

/** The marks of `page` by the decision they are of: what asks, and what is offered. */
function askedIn(page: Document): { readonly asks: Element; readonly offers: Element[] }[] {
  const all: { asks: Element; offers: Element[] }[] = [];
  for (const one of allIn(page, MARKED)) {
    if (one.hasAttribute("data-decision")) all.push({ asks: one, offers: [] });
    if (one.hasAttribute("data-option")) all.at(-1)?.offers.push(one);
  }
  return all;
}

const isDrawn = (one: Element) => one.isConnected && one.closest("head") === null;

const IS_ASKED = "asked";
const IS_OFFERED = "offered";

/**
 * What the app writes into a page for each of its `decisions`: a number after the question, and a ring
 * before each option, both to press. An option takes the press on all of it, or by its ring alone where
 * all of it would be in the way of the page's own. A decision that isn't drawn, or asks or offers
 * something else by now, gets none.
 *
 * All of it is named by `unguessed`, which the page can't know. `inFrames` has each link go to an empty
 * frame of the app's own: Chromium empties what a blocked link goes to, and it is seen which that is.
 *
 * What was answered shows without a script: the app sends the frame to a place in the page, a rule
 * makes the mark show while that is the page's target, and a transition that never ends keeps it so
 * once another is.
 */
export function marksOf(
  decisions: readonly PageDecision[],
  unguessed: string,
  inFrames: boolean,
): Marks {
  const name = `bz-${unguessed}`;
  /** On what the app writes, and on what of the page's it marks. */
  const [own, its] = [`data-${name}`, `data-${name}-its`];
  const presses = new Map<string, Press>();
  const links: OwnLink[] = [];
  const linkOf = (press: Press, place: string) => {
    // Of the app's own origin, so that the browser reports it whole. None is ever gone to.
    const href = new URL(`/answer/${unguessed}/${place}`, window.location.origin).href;
    presses.set(href, press);
    const link = { href, frame: inFrames ? `${name}-${links.length}` : null };
    links.push(link);
    return link;
  };
  const written = decisions.map((decision) => {
    const { number, options, shown } = decision;
    const link = linkOf({ is: "decision", number, shown }, `${number}`);
    const offers = options.map(({ label }, n) =>
      linkOf({ is: "option", number, label, shown }, `${number}/${n + 1}`),
    );
    return { decision, link, offers };
  });
  const placeOf = (number: number, pick: Picked | null) => `${name}-${number}-${pick ?? "none"}`;
  const handAt = (number: number, goes: boolean) => `${name}-${goes ? "to" : "at"}-${number}`;

  const made = <Tag extends keyof HTMLElementTagNameMap>(tag: Tag, is: string, id?: string) => {
    const one = document.createElement(tag);
    one.setAttribute(own, is);
    if (id !== undefined) one.setAttribute("id", id);
    return one;
  };
  const linkTo = ({ href, frame }: OwnLink, is: string, says: string) => {
    const one = made("a", is);
    one.setAttribute("href", href);
    if (frame !== null) one.target = frame;
    one.setAttribute("aria-label", says);
    return one;
  };
  const into = (page: Document) => {
    if (written.length === 0) return () => false;
    const asked = askedIn(page);
    const covering = coveringIn(page);
    const write = ({ decision, link, offers }: (typeof written)[number]): boolean => {
      const { number, question, options } = decision;
      const marked = asked[number - 1];
      if (marked === undefined || !isDrawn(marked.asks)) return false;
      const { asks } = marked;
      if (compared(asks.getAttribute("data-decision") ?? "") !== compared(question)) return false;
      const place = ownIn(asks, CELLS[asks.localName] ?? HEADINGS) ?? asks;
      const badge = linkTo(link, "number", `Decision ${number}: answer it`);
      badge.textContent = `${number}`;
      const places = [placeOf(number, null), placeOf(number, "words"), handAt(number, false)];
      if (decision === written[0]?.decision) places.push(handAt(NO_DECISION, false));
      const hidden = places.map((id) => made("b", "place", id));
      const whole = place.closest(CLOSED_TO_LINKS);
      // The number never begins a line by itself, so nothing a line may break at stands before it.
      const all = [...hidden, "\u00a0\u2060", badge];
      const goal = made("b", "to", handAt(number, true));
      if (whole === null) {
        place.prepend(goal);
        place.append(...all);
      } else whole.after(goal, ...all);
      // Over a part of its own, else the tint would cover more than the question.
      if (whole === null) {
        badge.setAttribute(own, "number band");
        place.setAttribute(its, IS_ASKED);
      }
      const isSame =
        marked.offers.length === options.length &&
        options.every(({ label, why }, n) => {
          const words = marked.offers[n]?.getAttribute("data-option") ?? "";
          return optionWords(words) === optionWords(`${label}${why ?? ""}`);
        });
      if (!isSame) return true;
      for (const [n, to] of offers.entries()) {
        const option = marked.offers[n];
        if (option === undefined || !isDrawn(option)) continue;
        const pick = linkTo(to, "", `Pick ${options[n]?.label}`);
        pick.append(made("span", "dot"));
        // A ring among what is laid out one by one would take the place of the first.
        const start =
          (covering.hasItems(option)
            ? option.querySelector(`:scope > :first-child:not(${CLOSED_TO_LINKS})`)
            : null) ?? startOf(option);
        const closed = start.closest(CLOSED_TO_LINKS);
        const isPlain = option === start && !["class", "style"].some((a) => option.hasAttribute(a));
        const hangs = isPlain && option.matches("p, ul > li");
        const cover = closed === null ? covering.of(option, start) : "alone";
        const kind = hangs ? `hangs ${cover}` : cover;
        pick.setAttribute(own, `option option-${number}-${n + 1} ${kind}`);
        const both = [made("b", "place", placeOf(number, n + 1)), pick];
        if (closed === null) {
          start.prepend(...both);
          const box = option.matches("p, li") && hangs ? ` ${option.localName}` : "";
          option.setAttribute(its, `${option.getAttribute(its) ?? ""} ${IS_OFFERED}${box}`.trim());
        } else closed.before(...both);
      }
      return true;
    };
    return () => written.map(write).includes(true);
  };
  const style = written.length === 0 ? "" : styleOf(name, own, its, decisions, placeOf, handAt);
  return { ours: { style, links, into }, presses, placeOf, handAt };
}

/** Stands for no decision, as they count from 1: at hand where none is. */
export const NO_DECISION = 0;

/** How strong the tint is over what is at hand or picked. */
const TINT = "opacity: 0.15";
/** Keeps a value for good once it changed. */
const KEPT = "0s linear 1e9s";

/** Declarations the page can't take back, as they are in the first of its layers. */
const firm = (...all: readonly string[]) => all.map((one) => `${one} !important`).join("; ");

/** The page while one of the places `ids` is its target. */
const at = (...ids: readonly string[]) =>
  `html:has(:is(${ids.map((id) => `#${id}`).join(", ")}):target)`;

function styleOf(
  name: string,
  own: string,
  its: string,
  decisions: readonly PageDecision[],
  placeOf: Marks["placeOf"],
  handAt: Marks["handAt"],
): string {
  const ours = (is: string) => `[${own}~="${is}"]`;
  const theirs = (is: string) => `[${its}~="${is}"]`;
  // As the app has them now: the page knows none of its own. A page may be white in a dark app, so
  // what they fill keeps an outline in the page's own ink.
  const look = getComputedStyle(document.documentElement);
  const [hue, onHue] = ["--color-accent", "--color-on-accent"].map(
    (one) => look.getPropertyValue(one).trim() || "currentColor",
  );
  const tint = [
    'content: ""',
    "position: absolute",
    "border-radius: 7px",
    `background: ${hue}`,
    "opacity: 0",
    `transition: opacity ${KEPT}`,
  ];
  const rules = [
    `[${own}] { ${firm("all: unset")} }`,
    `[${own}]::before, [${own}]::after { ${firm("all: unset", "content: none")} }`,
    `${ours("place")} { ${firm("display: none")} }`,
    `${ours("to")} { ${firm("display: inline-block", "scroll-margin-block-start: 18vh")} }`,
    `${theirs(IS_ASKED)} { position: relative }`,
    `:is(h1, h2, h3, h4)${theirs(IS_ASKED)} { inline-size: fit-content }`,
    `${ours("number")} { ${firm(
      "font: 600 11px/1 system-ui, sans-serif",
      "padding: 2px 6px",
      "border: 1.5px solid currentColor",
      "border-radius: 99px",
      "white-space: nowrap",
      "vertical-align: 0.18em",
      "cursor: pointer",
      `transition: background-color ${KEPT}, color ${KEPT}`,
    )} }`,
    `${ours("band")}::after { ${firm(...tint, "inset: -5px", "pointer-events: none")} }`,
    `${theirs(IS_OFFERED)} { position: relative }`,
    // Its own links are pressed as themselves.
    `${theirs(IS_OFFERED)} a:not([${own}]) { position: relative; z-index: 1 }`,
    `${ours("option")} { ${firm("cursor: pointer")} }`,
    `${ours("alone")} { ${firm("position: relative")} }`,
    `:is(${ours("alone")}, ${ours("ring")}) > ${ours("dot")}::before { ${firm(
      'content: ""',
      "position: absolute",
      "inset: -3px -8px",
    )} }`,
    `${ours("option")}::after { ${firm(...tint, "inset: -3px -5px")} }`,
    `:is(${ours("alone")}, ${ours("ring")})::after { ${firm("pointer-events: none")} }`,
    `tr > * > ${ours("option")}::after { ${firm("inset: 0 -5px")} }`,
    `${ours("dot")} { ${firm(
      "display: inline-block",
      "position: relative",
      "box-sizing: border-box",
      "inline-size: 15px",
      "block-size: 15px",
      "margin-inline-end: 8px",
      "border: 1.5px solid currentColor",
      "border-radius: 50%",
      "vertical-align: -2px",
    )} }`,
    `${ours("dot")}::after { ${firm(
      'content: ""',
      "position: absolute",
      "inset: 0",
      `border: 3px solid ${hue}`,
      "border-radius: 50%",
      `background: ${onHue}`,
      "opacity: 0",
      `transition: opacity ${KEPT}`,
    )} }`,
    // The ring stands where a list has its dot, or before the paragraph, whose words keep one edge.
    `${theirs("li")} { list-style: none }`,
    `${theirs("p")} { ${firm("padding-inline-start: 23px")} }`,
    `${ours("hangs")} { ${firm("margin-inline-start: -23px")} }`,
    `${theirs("li")} > ${ours("hangs")}::after { ${firm("inset-inline-start: -28px")} }`,
    `${ours("number")}:focus-visible, ${ours("option")}:focus-visible > ${ours("dot")} ` +
      `{ ${firm(`outline: 2px solid ${hue}`, "outline-offset: 2px")} }`,
    `@media (hover: hover) { ${ours("option")}:hover > ${ours("dot")} ` +
      `{ ${firm(`border-color: ${hue}`)} } }`,
    `@media (prefers-reduced-motion: no-preference) { html { scroll-behavior: smooth } }`,
  ];
  const every = `html:has(${ours("place")}:target, ${ours("to")}:target)`;
  for (const { number, options } of decisions) {
    const picks = options.map((_, n) => n + 1);
    const none = placeOf(number, null);
    const answers = [...picks, "words" as const].map((pick) => placeOf(number, pick));
    const hands = [handAt(number, false), handAt(number, true)];
    const mine = [none, ...answers, ...hands];
    const band = `#${none} ~ ${ours("band")}::after`;
    rules.push(
      `${at(...mine)} ${band} { ${firm(TINT, "transition: none")} }`,
      `${every}:not(:has(:is(${mine.map((id) => `#${id}`).join(", ")}):target)) ${band} ` +
        `{ ${firm("transition: none")} }`,
      `${at(...answers)} #${none} ~ ${ours("number")} { ${firm(
        `background-color: ${hue}`,
        `color: ${onHue}`,
        "transition: none",
      )} }`,
      `${at(none)} #${none} ~ ${ours("number")} { ${firm("transition: none")} }`,
    );
    for (const pick of picks) {
      const option = ours(`option-${number}-${pick}`);
      const marks = `:is(${option}, ${option} > ${ours("dot")})::after`;
      const others = [none, ...answers].filter((id) => id !== placeOf(number, pick));
      const isPicked = at(placeOf(number, pick));
      rules.push(
        `${isPicked} ${option}::after { ${firm(TINT, "transition: none")} }`,
        `${isPicked} ${option} > ${ours("dot")}::after { ${firm("opacity: 1", "transition: none")} }`,
        `${at(...others)} ${marks} { ${firm("opacity: 0", "transition: none")} }`,
      );
    }
  }
  return `<style>@layer ${name} {\n${rules.join("\n")}\n}</style>`;
}
