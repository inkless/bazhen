import { MOST_OF_A_PAGE } from "../../subjects/task-files.ts";

/**
 * The policy of ours a page is drawn under, ahead of any of its own, which can only add to it:
 * nothing is loaded, and only its own styles and the pictures written into it show. Its base keeps a
 * link to a place in the page inside it.
 */
const FRONT =
  `<!doctype html><meta http-equiv="Content-Security-Policy" ` +
  `content="default-src 'none'; style-src 'unsafe-inline'; img-src data:">` +
  `<base href="about:srcdoc" target="_self">`;

/**
 * A frame of ours at the page's end, which shows nothing: how many frames a closed page holds is all
 * it tells the app, and none tells that the browser emptied it.
 */
const MARKER = "<iframe hidden></iframe>";

/**
 * `html` as `framed` made it, drawn from the start where its first link to `address`, one it was
 * given, stands, with some of what is before it. Only Chromium does so, and only it empties a frame.
 */
export function startingAt(html: string, address: string): string {
  const rule =
    `<style>[href="${CSS.escape(address)}"]::before { content: ""; position: absolute; ` +
    `margin-block-start: -20vh; scroll-initial-target: nearest }</style>`;
  return html.startsWith(FRONT) ? FRONT + rule + html.slice(FRONT.length) : html;
}

/** What could load or open an address in spite of the policy and the sandbox, or name one later. */
const GONE = "script, link, base, template, iframe, frame, object, embed, set, animate";

/** The elements whose `href` is a picture to draw, not somewhere to go. */
const PICTURES: ReadonlySet<string> = new Set(["image", "feImage"]);

/** The elements whose `href` is somewhere to go by a click. */
const LINKS: ReadonlySet<string> = new Set(["a", "area"]);

/** What a link of the page carries beside its address: each of these as given here, or not at all. */
type Manner = Readonly<Record<string, string | null>>;

/** What would tell another address of the click, or this one more than a click does. */
const TELLS: Manner = { ping: null, attributionsrc: null, referrerpolicy: null, download: null };

/** A link to an address of the app's has the frame go there. */
const IN_PLACE: Manner = { ...TELLS, target: null };

/**
 * A link to a site opens a tab of its own. That one runs as any other and isn't held by the frame's
 * sandbox, so nothing may give it a hold on the app's: Safari gives one with `target="_top"`.
 */
const IN_A_TAB: Manner = { ...TELLS, target: "_blank", rel: "noopener noreferrer" };

/** A link of the app's own, written beside a decision the page asks for. */
export interface Beside {
  /** Which of the page's decisions it is, counted from 1. */
  readonly number: number;
  /** What that asks: a page that has other words there by now gets no link. */
  readonly question: string;
  readonly href: string;
  readonly id: string;
}

/** How often a page is read again at most; what still isn't clean then isn't drawn. */
const MOST_ROUNDS = 5;

/**
 * The most a page may be made of, and how long it may take to read, in all its rounds: a few
 * kilobytes can be read as millions of elements, or take minutes to be read as a few.
 */
const MOST_ELEMENTS = 100_000;
const DEEPEST = 256;
/** The most attributes one element has, and all have; all are no longer than a page may be. */
const MOST_ATTRIBUTES = 500;
const MOST_ATTRIBUTES_IN_ALL = 200_000;
const MOST_MS = 500;
/** How much of a page is read between two looks at the time and its depth: each tag can be many. */
const STEP = /(?:[^<]*<){1,8}[^<]*/g;
/** How many steps are between two counts of its elements, which take longer. */
const COUNTED = 64;

/** How deep the last element of `page` stands, which is where what is read next goes. */
function depthOf(page: Document): number {
  let depth = 0;
  for (let at = page.documentElement?.lastElementChild; at != null; at = at.lastElementChild) {
    depth += 1;
  }
  return depth;
}

/** Whether `html` can be read by `until` and is of a size to draw: it is read in steps to there. */
function isLight(html: string, until: number): boolean {
  const page = document.implementation.createHTMLDocument("");
  const all = page.getElementsByTagName("*");
  page.open();
  let step = 0;
  for (const [part] of html.matchAll(STEP)) {
    page.write(part);
    if (performance.now() > until || depthOf(page) > DEEPEST) return false;
    if (step % COUNTED === 0 && all.length > MOST_ELEMENTS) return false;
    step += 1;
  }
  page.close();
  return all.length <= MOST_ELEMENTS && hasFewAttributes(all);
}

/** Whether what `all` carry is little enough to look through, and to write out again. */
function hasFewAttributes(all: HTMLCollectionOf<Element>): boolean {
  let count = 0;
  let length = 0;
  for (const { attributes } of Array.from(all)) {
    count += attributes.length;
    if (attributes.length > MOST_ATTRIBUTES || count > MOST_ATTRIBUTES_IN_ALL) return false;
    for (const { name, value } of Array.from(attributes)) length += name.length + value.length;
    if (length > MOST_OF_A_PAGE) return false;
  }
  return true;
}

/** Gives each picture of `page` the address `srcOf` has for it, and answers whether one had one. */
function placed(page: Document, srcOf: (src: string) => string | undefined): boolean {
  let had = false;
  for (const image of page.querySelectorAll("img[src]")) {
    const src = srcOf(image.getAttribute("src") ?? "");
    if (src === undefined) continue;
    image.setAttribute("src", src);
    // Either would be drawn in its place, and loads nothing.
    image.removeAttribute("srcset");
    for (const source of image.closest("picture")?.querySelectorAll("source") ?? [])
      source.remove();
    had = true;
  }
  return had;
}

/** The address a link is given by the one it has, if it is given one. */
type HrefOf = (href: string) => string | undefined;

/**
 * Gives each link of `page` the address `hrefOf` or `siteOf` has for it, and has it open as such a one
 * does. Answers whether there was any of that to do; `given` are the addresses.
 */
function linked(page: Document, hrefOf: HrefOf, siteOf: HrefOf, given: Map<string, Manner>) {
  let had = false;
  const put = (link: Element, name: string, value: string | null) => {
    if (link.getAttribute(name) === value) return;
    if (value === null) link.removeAttribute(name);
    else link.setAttribute(name, value);
    had = true;
  };
  for (const link of page.querySelectorAll("a[href], area[href]")) {
    const href = link.getAttribute("href") ?? "";
    let manner = given.get(href);
    if (manner === undefined) {
      const inPlace = hrefOf(href);
      const to = inPlace ?? siteOf(href);
      if (to === undefined) continue;
      manner = inPlace === undefined ? IN_A_TAB : IN_PLACE;
      given.set(to, manner);
      put(link, "href", to);
    }
    for (const [name, value] of Object.entries(manner)) put(link, name, value);
  }
  return had;
}

/**
 * Takes every way out of `page` but for what is `ours` and links to an address `given`, and answers
 * whether it had one.
 */
function closed(
  page: Document,
  ours: readonly (Element | null)[],
  given: ReadonlyMap<string, Manner>,
): boolean {
  let had = false;
  for (const element of page.querySelectorAll(GONE)) {
    if (ours.includes(element)) continue;
    element.remove();
    had = true;
  }
  for (const element of page.querySelectorAll("*")) {
    if (ours.includes(element)) continue;
    for (const name of element.getAttributeNames()) {
      const value = element.getAttribute(name) ?? "";
      if (!name.endsWith("href") || value.startsWith("#")) continue;
      if (PICTURES.has(element.localName) && value.startsWith("data:image/")) continue;
      if (LINKS.has(element.localName) && name === "href" && given.has(value)) continue;
      element.removeAttribute(name);
      had = true;
    }
  }
  return had;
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
};

/** What can't hold a link that is one, or that shows: the link comes after it. */
const CLOSED_TO_LINKS =
  "a, button, select, textarea, input, img, br, hr, wbr, area, svg, math, picture, video, audio, " +
  "canvas, meter, progress, style, title, xmp, noembed, noframes";

/**
 * How a link of the app's looks in a page, whatever its styles say of links: as the words around it,
 * whose colour can be read there. Its focus shows as the browser has it.
 */
const PLAIN_LINK = [
  "all: unset",
  "outline: revert",
  "font: 0.875rem system-ui, sans-serif",
  "color: inherit",
  "text-decoration: underline",
  "white-space: nowrap",
  // What the page's own styles put before or after its words stays in its box, and takes no click
  // elsewhere.
  "display: inline-block",
  "contain: paint",
  "cursor: pointer",
]
  .map((rule) => `${rule} !important`)
  .join("; ");

/** Words as they compare: the daemon gives them with no line's end and nothing that doesn't show. */
const compared = (words: string) => words.replace(/[\p{C}\p{Z}\s]/gu, "");

/** Where in the element `asks` a link stands: in what heads it, if that is of no other mark's. */
function placeIn(asks: Element): Element {
  const parts = asks.querySelectorAll(CELLS[asks.localName] ?? HEADINGS);
  const isOwn = (part: Element) => part.closest("[data-decision], [data-option]") === asks;
  return [...parts].find(isOwn) ?? asks;
}

/**
 * Writes each of `links` beside its decision of `page`, whose `asked` are all that it had, and answers
 * whether it wrote one. A decision that was taken out, or asks something else, gets none.
 */
function besides(
  page: Document,
  asked: readonly Element[],
  links: readonly Beside[],
  given: Map<string, Manner>,
): boolean {
  let had = false;
  for (const { number, question, href, id } of links) {
    const asks = asked[number - 1];
    if (!asks?.isConnected || page.head.contains(asks)) continue;
    if (compared(asks.getAttribute("data-decision") ?? "") !== compared(question)) continue;
    const link = page.createElement("a");
    link.setAttribute("href", href);
    link.setAttribute("id", id);
    link.setAttribute("style", PLAIN_LINK);
    link.textContent = "Answer";
    const place = placeIn(asks);
    const whole = place.closest(CLOSED_TO_LINKS);
    // A space, not a margin: it goes where the link begins a line.
    if (whole === null) place.append(" ", link);
    else whole.after(" ", link);
    given.set(href, IN_PLACE);
    had = true;
  }
  return had;
}

/** The last frame of `page`, if it is one that only is there, whoever wrote it. */
function markerIn(page: Document): Element | null {
  const last = [...page.querySelectorAll("iframe")].at(-1);
  const isBare = last?.attributes.length === 1 && last.hidden && last.childNodes.length === 0;
  return isBare ? last : null;
}

/**
 * The page a sandboxed frame draws of `text`, an HTML file no one vouches for, or undefined if it
 * can't be made safe or would hold the app up. A link out of it is left as plain words, unless
 * `hrefOf` gives it an address of the app's, by the one it has: a click has the frame go there, which
 * the app's own policy blocks and tells the app of. Or `siteOf` gives it a site's, and a click opens
 * that in a tab of its own. One to a place in the page goes there; opened in
 * a tab of its own, it shows nothing of the file.
 *
 * `srcOf` may give a picture another address, by the one it has. Each of `links` is written beside its
 * decision, last of all, so that nothing of the page is read with it; its address must be one the page
 * can't guess.
 *
 * What is handed out is the very string that was read and found to have nothing to take: the same
 * text after another start, or written out again, may be read as other elements.
 */
export function framed(
  text: string,
  srcOf: (src: string) => string | undefined = () => undefined,
  hrefOf: HrefOf = () => undefined,
  siteOf: HrefOf = () => undefined,
  links: readonly Beside[] = [],
): string | undefined {
  const until = performance.now() + MOST_MS;
  const given = new Map<string, Manner>();
  let html = FRONT + text + MARKER;
  for (let round = 0; round < MOST_ROUNDS; round += 1) {
    if (!isLight(html, until)) return undefined;
    let page = new DOMParser().parseFromString(html, "text/html");
    // Text that ends in a field or a comment it never closes takes it for words of its own. Written
    // out again without it, that is closed.
    const isOpen = markerIn(page) === null;
    if (isOpen) {
      page = new DOMParser().parseFromString(html.slice(0, -MARKER.length), "text/html");
    }
    // The first of each, as nothing of the file's can come before them.
    const ours = [page.querySelector("meta"), page.querySelector("base"), markerIn(page)];
    const asked = round === 0 ? [...page.querySelectorAll("[data-decision]")] : [];
    const hadPicture = placed(page, srcOf);
    const hadLink = linked(page, hrefOf, siteOf, given);
    const wasClosed = !closed(page, ours, given);
    const hasNew = round === 0 && besides(page, asked, links, given);
    if (wasClosed && !hadPicture && !hadLink && !isOpen && !hasNew) return html;
    for (const element of ours) element?.remove();
    html = FRONT + page.documentElement.outerHTML + MARKER;
  }
  return undefined;
}
