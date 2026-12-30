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
export const GONE = "script, link, base, template, iframe, frame, object, embed, set, animate";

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

/** A link of the app's own, whose address the page can't guess. */
export interface OwnLink {
  readonly href: string;
  /** The name of the frame at the page's end that a click has go there, or null for the page itself. */
  readonly frame: string | null;
}

/** What the app writes into a page of one kind, such as its marks. */
export interface Ours {
  /** Its style, which stands ahead of all the page's: the first layer wins with what is important. */
  readonly style: string;
  readonly links: readonly OwnLink[];
  /**
   * Finds its places in `page` while that has all it came with, and nothing of the app's. What it
   * answers writes into them once the page is closed off, and tells whether there was any.
   */
  readonly into: (page: Document) => () => boolean;
}

/** What an empty frame of the app's holds, so that it is told from one the browser emptied. */
const HELD = "<iframe></iframe>";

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

/**
 * What a page or one of its elements is asked, by what the browser itself has for that: in a page and
 * in a form, an element of the same name stands in its place.
 */
export const allIn = (page: Document, selector: string): readonly Element[] =>
  Array.from(Document.prototype.querySelectorAll.call(page, selector));
const firstIn = (page: Document, selector: string) =>
  Document.prototype.querySelector.call(page, selector);
const rootOf = (page: Document): Element | null =>
  Reflect.get(Document.prototype, "documentElement", page);
const lastOf = (element: Element): Element | null =>
  Reflect.get(Element.prototype, "lastElementChild", element);
const attributesOf = (element: Element): NamedNodeMap =>
  Reflect.get(Element.prototype, "attributes", element);

/** How deep the last element of `page` stands, which is where what is read next goes. */
function depthOf(page: Document): number {
  let depth = -1;
  for (let at = rootOf(page); at !== null; at = lastOf(at)) depth += 1;
  return depth;
}

/** Whether `html` can be read by `until` and is of a size to draw: it is read in steps to there. */
function isLight(html: string, until: number): boolean {
  const page = document.implementation.createHTMLDocument("");
  const all = page.getElementsByTagName("*");
  page.open();
  let step = 0;
  for (const [part] of html.matchAll(STEP)) {
    Document.prototype.write.call(page, part);
    if (performance.now() > until || depthOf(page) > DEEPEST) return false;
    if (step % COUNTED === 0 && all.length > MOST_ELEMENTS) return false;
    step += 1;
  }
  Document.prototype.close.call(page);
  return all.length <= MOST_ELEMENTS && hasFewAttributes(all);
}

/** Whether what `all` carry is little enough to look through, and to write out again. */
function hasFewAttributes(all: HTMLCollectionOf<Element>): boolean {
  let count = 0;
  let length = 0;
  for (const element of Array.from(all)) {
    const attributes = attributesOf(element);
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
  for (const image of allIn(page, "img[src]")) {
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
  for (const link of allIn(page, "a[href], area[href]")) {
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
  for (const element of allIn(page, GONE)) {
    if (ours.includes(element)) continue;
    element.remove();
    had = true;
  }
  for (const element of allIn(page, "*")) {
    if (ours.includes(element)) continue;
    for (const { name, value } of Array.from(attributesOf(element))) {
      if (!name.endsWith("href") || value.startsWith("#")) continue;
      if (PICTURES.has(element.localName) && value.startsWith("data:image/")) continue;
      if (LINKS.has(element.localName) && name === "href" && given.has(value)) continue;
      Element.prototype.removeAttribute.call(element, name);
      had = true;
    }
  }
  return had;
}

/** The frames of `page` that are the last things in it, if they are those the app put there. */
function endIn(page: Document, names: readonly string[]): readonly Element[] | null {
  const last = allIn(page, "iframe").slice(-names.length - 1);
  const isOurs = (frame: Element, n: number) => {
    if (!(frame instanceof HTMLIFrameElement)) return false;
    const name = names[n];
    const has = name === undefined ? 1 : 3;
    const isNamed = name === undefined || (frame.name === name && frame.srcdoc === HELD);
    const isBare = frame.attributes.length === has && frame.childNodes.length === 0;
    return isBare && frame.hidden && isNamed;
  };
  return last.length === names.length + 1 && last.every(isOurs) ? last : null;
}

/**
 * The page a sandboxed frame draws of `text`, an HTML file no one vouches for, or undefined if it
 * can't be made safe or would hold the app up. A link out of it is left as plain words, unless
 * `hrefOf` gives it an address of the app's, by the one it has: a click has the frame go there, which
 * the app's own policy blocks and tells the app of. Or `siteOf` gives it a site's, and a click opens
 * that in a tab of its own. One to a place in the page goes there; opened in
 * a tab of its own, it shows nothing of the file.
 *
 * `srcOf` may give a picture another address, by the one it has. Each of `ours` is written in, in
 * their order, once nothing of the page is left to take, and read again with it.
 *
 * What is handed out is the very string that was read and found to have nothing to take: the same
 * text after another start, or written out again, may be read as other elements.
 */
export function framed(...asked: Parameters<typeof read>): string | undefined {
  try {
    return read(...asked);
  } catch {
    // A page that can't be read is shown as its text.
    return undefined;
  }
}

function read(
  text: string,
  srcOf: (src: string) => string | undefined = () => undefined,
  hrefOf: HrefOf = () => undefined,
  siteOf: HrefOf = () => undefined,
  ...ours: readonly Ours[]
): string | undefined {
  const until = performance.now() + MOST_MS;
  const given = new Map<string, Manner>();
  const styles = ours.flatMap(({ style }) => (style === "" ? [] : style));
  const front = FRONT + styles.join("");
  const names = ours.flatMap(({ links }) => links.flatMap(({ frame }) => frame ?? []));
  const end = names
    .map((name) => `<iframe hidden name="${name}" srcdoc="${HELD}"></iframe>`)
    .join("");
  let html = front + text + end + MARKER;
  for (let round = 0; round < MOST_ROUNDS; round += 1) {
    if (!isLight(html, until)) return undefined;
    let page = new DOMParser().parseFromString(html, "text/html");
    // Text that ends in a field or a comment it never closes takes it for words of its own. Written
    // out again without it, that is closed.
    const isOpen = endIn(page, names) === null;
    if (isOpen) {
      const own = html.slice(0, -(end + MARKER).length);
      page = new DOMParser().parseFromString(own, "text/html");
    }
    // The first of each, as nothing of the file's can come before them.
    const kept = [
      firstIn(page, "meta"),
      firstIn(page, "base"),
      ...allIn(page, "style").slice(0, styles.length),
      ...(endIn(page, names) ?? []),
    ];
    const writes = round === 0 ? ours.map(({ links, into }) => ({ links, write: into(page) })) : [];
    const hadPicture = placed(page, srcOf);
    const hadLink = linked(page, hrefOf, siteOf, given);
    const wasClosed = !closed(page, kept, given);
    let hasNew = false;
    for (const { links, write } of writes) {
      if (!write()) continue;
      hasNew = true;
      for (const { href, frame } of links) given.set(href, { ...TELLS, target: frame });
    }
    if (wasClosed && !hadPicture && !hadLink && !isOpen && !hasNew) return html;
    for (const element of kept) element?.remove();
    html = front + (rootOf(page)?.outerHTML ?? "") + end + MARKER;
  }
  return undefined;
}
