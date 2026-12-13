// What the homepage in site/ must hold before Pages publishes it: links and assets that resolve,
// images that keep their space and say what they show, nothing loaded from another origin, text
// that stays readable, and a page small enough to load fast on a phone.
import { gzipSync } from "node:zlib";

/** The site's files, by their path under site/. */
export type SiteFiles = ReadonlyMap<string, Uint8Array>;

/** Where Pages serves the site: an absolute URL under it names a file of the site. */
export const SITE_URL = "https://inkless.github.io/bazhen/";

/** The most the page's HTML, CSS and JavaScript may weigh, gzipped, in bytes. */
export const TEXT_BUDGET = 30 * 1024;
/** The most all the site's images may weigh together, in bytes. */
export const IMAGE_BUDGET = 700 * 1024;
/** The most the images a first view of the page loads may weigh, in bytes. */
export const EAGER_IMAGE_BUDGET = 250 * 1024;
/** WCAG's AA contrast for body text. */
export const MIN_CONTRAST = 4.5;

/**
 * Every text colour the page's CSS sets, on each background it sits on: custom properties by
 * name, other colours as hex. Translucent backgrounds are left out, since their contrast
 * depends on what is under them; the opaque colour under each is listed instead.
 */
export const TEXT_PAIRS: readonly (readonly [string, string])[] = [
  ["--ink", "--bg"],
  ["--ink", "--rail"],
  ["--ink", "--card"],
  ["--ink", "--verm-bg"],
  ["--ink", "#FFF7F4"],
  ["--ink2", "--bg"],
  ["--ink2", "--card"],
  ["--muted", "--bg"],
  ["--muted", "--rail"],
  ["--muted", "--card"],
  ["--cobalt", "--bg"],
  ["--cobalt", "--rail"],
  ["--cobalt", "--card"],
  ["--verm", "--bg"],
  ["--verm", "--rail"],
  ["--jade", "--jade-bg"],
  ["--amber", "--amber-bg"],
  ["--d-ink", "--d-bg"],
  ["--d-ink", "--d-card"],
  ["--d-muted", "--d-bg"],
  ["--d-muted", "--d-card"],
  ["--d-verm", "--d-bg"],
  ["#93A9FF", "--d-bg"],
  ["#1A0A05", "--d-verm"],
  ["#C9CDC8", "--d-card"],
  ["--d-jade", "#11301F"],
  ["--d-amber", "#33260F"],
  ["#ECEEEA", "#111315"],
  ["#9AA09B", "#111315"],
  ["#FF7452", "#111315"],
];

const TEXT = /\.(?:html|css|js|svg)$/;
const IMAGE = /\.(?:webp|png|jpe?g|gif|avif)$/;
// HTML names its tags and attributes in any case: `<SCRIPT SRC=…>` loads a script as `<script src=…>`
// does, so both are matched in any case and read in lower case.
const TAG = /<(img|source|script|link|a|meta)\b([^>]*)>/gi;
const ATTR = /([\w:-]+)(?:\s*=\s*"([^"]*)")?/gi;

interface Tag {
  name: string;
  attrs: Map<string, string>;
}

function tagsOf(html: string): Tag[] {
  return [...html.matchAll(TAG)].map(([, name = "", body = ""]) => ({
    name: name.toLowerCase(),
    attrs: new Map(
      [...body.matchAll(ATTR)].map(([, key = "", value = ""]) => [key.toLowerCase(), value]),
    ),
  }));
}

/** Whether a reference leaves the site: it carries a scheme, or starts `//`. */
function isRemote(ref: string): boolean {
  return /^(?:[a-z][\w+.-]*:|\/\/)/i.test(ref);
}

/** The site file a reference names, or undefined for one outside the site. */
function localPath(ref: string): string | undefined {
  const bare = ref.split(/[?#]/)[0] ?? "";
  if (bare.startsWith(SITE_URL)) return bare.slice(SITE_URL.length) || "index.html";
  if (isRemote(bare) || bare === "") return undefined;
  return bare.replace(/^\.?\//, "") || "index.html";
}

/** `srcset`'s URLs, without their width or density descriptors. */
function srcsetUrls(srcset: string): string[] {
  return srcset
    .split(",")
    .map((candidate) => candidate.trim().split(/\s+/)[0] ?? "")
    .filter((url) => url !== "");
}

function decode(bytes: Uint8Array): string {
  return new TextDecoder().decode(bytes);
}

/** WCAG's relative luminance of a `#RRGGBB` colour. */
function luminance(hex: string): number {
  const channels = [1, 3, 5].map((i) => Number.parseInt(hex.slice(i, i + 2), 16) / 255);
  const [r = 0, g = 0, b = 0] = channels.map((c) =>
    c <= 0.039_28 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4,
  );
  return 0.2126 * r + 0.7152 * g + 0.0722 * b;
}

/** WCAG's contrast ratio between two `#RRGGBB` colours. */
export function contrastRatio(a: string, b: string): number {
  const [hi, lo] = [luminance(a), luminance(b)].toSorted((x, y) => y - x);
  return ((hi ?? 0) + 0.05) / ((lo ?? 0) + 0.05);
}

function referenceFailures(files: SiteFiles, html: string, tags: Tag[]): string[] {
  const out: string[] = [];
  const ids = new Set([...html.matchAll(/\bid="([^"]+)"/g)].map(([, id]) => id));
  for (const { name, attrs } of tags) {
    const refs = [attrs.get("src"), ...srcsetUrls(attrs.get("srcset") ?? "")];
    const rel = attrs.get("rel") ?? "";
    if (name === "link" && rel !== "canonical") refs.push(attrs.get("href"));
    if (name === "meta" && /^og:image$|^twitter:image$/.test(attrs.get("property") ?? ""))
      refs.push(attrs.get("content"));
    for (const ref of refs.filter((r) => r !== undefined)) {
      const local = localPath(ref);
      // A share preview's image is fetched by whoever shows the link, not by the page.
      if (local === undefined && name !== "meta")
        out.push(`<${name}> loads ${ref} from another origin.`);
      else if (local !== undefined && !files.has(local))
        out.push(`<${name}> names ${ref}, which the site lacks.`);
    }
    const href = attrs.get("href");
    if (name === "a" && href !== undefined) {
      if (href.startsWith("#")) {
        if (href.length > 1 && !ids.has(href.slice(1)))
          out.push(`<a href="${href}"> names no element.`);
      } else {
        const local = localPath(href);
        if (local !== undefined && !files.has(local))
          out.push(`<a href="${href}"> names a file the site lacks.`);
      }
    }
  }
  for (const [, id = ""] of html.matchAll(/\bdata-copy="([^"]*)"/g))
    if (!ids.has(id)) out.push(`A Copy button names #${id}, which no element has.`);
  for (const [, ref = ""] of html.matchAll(/(?:url\(\s*["']?|@import\s+["'])([^"')\s]+)/g))
    if (isRemote(ref) && !ref.startsWith("data:"))
      out.push(`The CSS loads ${ref} from another origin.`);
  return out;
}

function imageFailures(tags: Tag[]): string[] {
  const out: string[] = [];
  for (const { name, attrs } of tags.filter((t) => t.name === "img")) {
    const src = attrs.get("src") ?? "(no src)";
    for (const attr of ["alt", "width", "height"])
      if (!attrs.has(attr)) out.push(`<${name} src="${src}"> lacks ${attr}.`);
  }
  return out;
}

function contrastFailures(html: string): string[] {
  const tokens = new Map(
    [...html.matchAll(/(--[\w-]+)\s*:\s*(#[0-9A-Fa-f]{6})\b/g)].map(([, k = "", v = ""]) => [k, v]),
  );
  const out: string[] = [];
  for (const [fg, bg] of TEXT_PAIRS) {
    const [a, b] = [fg, bg].map((c) => (c.startsWith("--") ? tokens.get(c) : c));
    if (a === undefined || b === undefined) {
      out.push(`The page sets no colour for ${a === undefined ? fg : bg}.`);
      continue;
    }
    const ratio = contrastRatio(a, b);
    if (ratio < MIN_CONTRAST)
      out.push(`${fg} on ${bg} has contrast ${ratio.toFixed(2)}, under ${MIN_CONTRAST}.`);
  }
  return out;
}

function budgetFailures(files: SiteFiles, tags: Tag[]): string[] {
  const out: string[] = [];
  let text = 0;
  let images = 0;
  for (const [path, bytes] of files) {
    if (TEXT.test(path)) text += gzipSync(bytes).length;
    if (IMAGE.test(path)) images += bytes.length;
  }
  const eager = new Set<string>();
  for (const { name, attrs } of tags) {
    if (name === "img" && attrs.get("loading") !== "lazy") eager.add(attrs.get("src") ?? "");
    if (name === "source") for (const url of srcsetUrls(attrs.get("srcset") ?? "")) eager.add(url);
  }
  const eagerBytes = [...eager]
    .map((ref) => files.get(localPath(ref) ?? "")?.length ?? 0)
    .reduce((sum, n) => sum + n, 0);
  if (text > TEXT_BUDGET)
    out.push(`HTML, CSS and JS weigh ${text} bytes gzipped, over ${TEXT_BUDGET}.`);
  if (images > IMAGE_BUDGET) out.push(`The images weigh ${images} bytes, over ${IMAGE_BUDGET}.`);
  if (eagerBytes > EAGER_IMAGE_BUDGET)
    out.push(`The images loaded first weigh ${eagerBytes} bytes, over ${EAGER_IMAGE_BUDGET}.`);
  return out;
}

/** What is wrong with the site, one sentence each: none when Pages may publish it. */
export function siteFailures(files: SiteFiles): string[] {
  const page = files.get("index.html");
  if (page === undefined) return ["The site has no index.html."];
  const html = decode(page);
  const tags = tagsOf(html);
  return [
    ...(/<html\b[^>]*\blang="[^"]+"/i.test(html) ? [] : ["<html> names no lang."]),
    ...referenceFailures(files, html, tags),
    ...imageFailures(tags),
    ...contrastFailures(html),
    ...budgetFailures(files, tags),
  ];
}
