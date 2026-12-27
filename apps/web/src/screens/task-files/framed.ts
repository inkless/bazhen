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

/** What could load or open an address in spite of the policy and the sandbox, or name one later. */
const GONE = "script, link, base, template, iframe, frame, object, embed, set, animate";

/** The elements whose `href` is a picture to draw, not somewhere to go. */
const PICTURES: ReadonlySet<string> = new Set(["image", "feImage"]);

/** The elements whose `href` is somewhere to go by a click. */
const LINKS: ReadonlySet<string> = new Set(["a", "area"]);

/** What has a link open elsewhere than in its frame, or tells another address of the click. */
const ELSEWHERE = ["target", "ping", "download"];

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

/**
 * Gives each link of `page` the address `hrefOf` has for it, and takes off it what would open it
 * elsewhere or tell of it. Answers whether there was any of that to do; `given` are the addresses.
 */
function linked(
  page: Document,
  hrefOf: (href: string) => string | undefined,
  given: Set<string>,
): boolean {
  let had = false;
  for (const link of page.querySelectorAll("a[href], area[href]")) {
    const href = link.getAttribute("href") ?? "";
    if (!given.has(href)) {
      const to = hrefOf(href);
      if (to === undefined) continue;
      link.setAttribute("href", to);
      given.add(to);
      had = true;
    }
    for (const name of ELSEWHERE) {
      had ||= link.hasAttribute(name);
      link.removeAttribute(name);
    }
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
  given: ReadonlySet<string>,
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

/**
 * The page a sandboxed frame draws of `text`, an HTML file no one vouches for, or undefined if it
 * can't be made safe or would hold the app up. A link out of it is left as plain words, unless
 * `hrefOf` gives it an address of the app's, by the one it has: a click has the frame go there, which
 * the app's own policy blocks and tells the app of. One to a place in the page goes there; opened in
 * a tab of its own, it shows nothing of the file.
 *
 * `srcOf` may give a picture another address, by the one it has.
 *
 * What is handed out is the very string that was read and found to have nothing to take: the same
 * text after another start, or written out again, may be read as other elements.
 */
export function framed(
  text: string,
  srcOf: (src: string) => string | undefined = () => undefined,
  hrefOf: (href: string) => string | undefined = () => undefined,
): string | undefined {
  const until = performance.now() + MOST_MS;
  const given = new Set<string>();
  let html = FRONT + text;
  for (let round = 0; round < MOST_ROUNDS; round += 1) {
    if (!isLight(html, until)) return undefined;
    const page = new DOMParser().parseFromString(html, "text/html");
    // The first of each, as nothing of the file's can come before them.
    const ours = [page.querySelector("meta"), page.querySelector("base")];
    const hadPicture = placed(page, srcOf);
    const hadLink = linked(page, hrefOf, given);
    if (!closed(page, ours, given) && !hadPicture && !hadLink) return html;
    for (const element of ours) element?.remove();
    html = FRONT + page.documentElement.outerHTML;
  }
  return undefined;
}
