import { describe, expect, it } from "vitest";
import {
  contrastRatio,
  EAGER_IMAGE_BUDGET,
  IMAGE_BUDGET,
  siteFailures,
  TEXT_BUDGET,
} from "./site-check.ts";

const TOKENS = [
  "--bg:#FCFCFA;--rail:#F1F2EE;--card:#FFFFFF;--ink:#15171A;--ink2:#33373B;--muted:#5C6168;",
  "--verm:#C4361A;--verm-bg:#FBE6DF;--jade:#12704A;--jade-bg:#DFF1E7;--cobalt:#2A4FB5;",
  "--amber:#875100;--amber-bg:#FAEED6;--d-bg:#0E1012;--d-card:#1C2024;--d-ink:#ECEEEA;",
  "--d-muted:#9AA09B;--d-verm:#FF7452;--d-jade:#4BCB90;--d-amber:#F0B44C;",
].join("");

/** A page that passes, with `body` in place of its body. */
function page(body: string, tokens = TOKENS): string {
  return [
    '<!doctype html><html lang="en"><head>',
    '<link rel="canonical" href="https://inkless.github.io/bazhen/">',
    '<link rel="icon" href="favicon.svg">',
    '<meta property="og:image" content="https://inkless.github.io/bazhen/media/a.webp">',
    `<style>:root{${tokens}}</style></head>`,
    `<body><main id="main">${body}</main><script src="copy.js" defer></script></body></html>`,
  ].join("");
}

const GOOD_BODY = [
  '<a href="#main">Top</a> <a href="https://github.com/">Out</a>',
  '<picture><source media="(max-width:640px)" srcset="media/b.webp">',
  '<img src="media/a.webp" width="10" height="10" alt="A"></picture>',
  '<img src="media/c.webp" width="10" height="10" alt="C" loading="lazy">',
  '<pre id="cmd">$ x</pre><button data-copy="cmd">Copy</button>',
].join("");

/** The site's files: `html` as its page, and the files it names, each `size` bytes. */
function site(html: string, sizes: Record<string, number> = {}): Map<string, Uint8Array> {
  const files = new Map<string, Uint8Array>([
    ["index.html", new TextEncoder().encode(html)],
    ["copy.js", new TextEncoder().encode("// copy")],
    ["favicon.svg", new TextEncoder().encode("<svg/>")],
  ]);
  for (const name of ["a", "b", "c"])
    files.set(`media/${name}.webp`, new Uint8Array(sizes[name] ?? 100));
  return files;
}

describe("siteFailures", () => {
  it("passes a page whose references resolve, images are described and colours read", () => {
    expect(siteFailures(site(page(GOOD_BODY)))).toEqual([]);
  });

  it("requires an index.html and a lang on it", () => {
    expect(siteFailures(new Map())).toEqual(["The site has no index.html."]);
    expect(siteFailures(site(page(GOOD_BODY).replace(' lang="en"', "")))).toEqual([
      "<html> names no lang.",
    ]);
  });

  it("flags a file, an anchor or a Copy target the site lacks", () => {
    const broken = page(
      `${GOOD_BODY}<img src="media/gone.webp" width="1" height="1" alt="">` +
        '<a href="#nowhere">x</a><a href="docs.html">y</a><button data-copy="none">Copy</button>',
    );
    expect(siteFailures(site(broken))).toEqual([
      "<img> names media/gone.webp, which the site lacks.",
      '<a href="#nowhere"> names no element.',
      '<a href="docs.html"> names a file the site lacks.',
      "A Copy button names #none, which no element has.",
    ]);
  });

  it("flags a share image under the site's URL that the site lacks", () => {
    const html = page(GOOD_BODY).replace('media/a.webp">', 'media/z.webp">');
    expect(siteFailures(site(html))).toEqual([
      "<meta> names https://inkless.github.io/bazhen/media/z.webp, which the site lacks.",
    ]);
  });

  it("flags a script, stylesheet, image or font from another origin", () => {
    const remote = page(
      `${GOOD_BODY}<script src="https://cdn.example/x.js"></script>` +
        '<link rel="stylesheet" href="//fonts.example/f.css">' +
        '<img src="https://img.example/a.png" width="1" height="1" alt="">',
      `${TOKENS}}@font-face{src:url("https://fonts.example/f.woff2")`,
    );
    expect(siteFailures(site(remote))).toEqual([
      "<script> loads https://cdn.example/x.js from another origin.",
      "<link> loads //fonts.example/f.css from another origin.",
      "<img> loads https://img.example/a.png from another origin.",
      "The CSS loads https://fonts.example/f.woff2 from another origin.",
    ]);
  });

  it("reads tags and attributes in any case, as a browser does", () => {
    const shouted = page(
      `${GOOD_BODY}<SCRIPT SRC="https://cdn.example/x.js"></SCRIPT>` +
        '<Img Src="media/c.webp" LOADING="lazy">',
    ).replace('<html lang="en">', '<HTML LANG="en">');
    expect(siteFailures(site(shouted))).toEqual([
      "<script> loads https://cdn.example/x.js from another origin.",
      '<img src="media/c.webp"> lacks alt.',
      '<img src="media/c.webp"> lacks width.',
      '<img src="media/c.webp"> lacks height.',
    ]);
  });

  it("flags an image without alt, width or height", () => {
    const html = page(`${GOOD_BODY}<img src="media/c.webp" loading="lazy">`);
    expect(siteFailures(site(html))).toEqual([
      '<img src="media/c.webp"> lacks alt.',
      '<img src="media/c.webp"> lacks width.',
      '<img src="media/c.webp"> lacks height.',
    ]);
  });

  it("flags a text colour under 4.5:1 on its background, and a colour the page doesn't set", () => {
    const html = page(GOOD_BODY, TOKENS.replace("--muted:#5C6168", "--muted:#8A8F96"));
    expect(siteFailures(site(html))).toEqual([
      "--muted on --bg has contrast 3.17, under 4.5.",
      "--muted on --rail has contrast 2.90, under 4.5.",
      "--muted on --card has contrast 3.26, under 4.5.",
    ]);
    expect(siteFailures(site(page(GOOD_BODY, TOKENS.replace("--jade-bg:#DFF1E7;", ""))))).toEqual([
      "The page sets no colour for --jade-bg.",
    ]);
  });

  it("flags images over their budget, counting a <source> as loaded first", () => {
    expect(siteFailures(site(page(GOOD_BODY), { a: 150_000, b: 150_000 }))).toEqual([
      `The images loaded first weigh 300000 bytes, over ${EAGER_IMAGE_BUDGET}.`,
    ]);
    expect(siteFailures(site(page(GOOD_BODY), { c: IMAGE_BUDGET }))).toEqual([
      `The images weigh ${IMAGE_BUDGET + 200} bytes, over ${IMAGE_BUDGET}.`,
    ]);
  });

  it("flags HTML, CSS and JS over their budget gzipped", () => {
    // Random-looking text gzips to about its own size.
    let noise = "";
    for (let i = 0; noise.length < TEXT_BUDGET * 2; i++)
      noise += Math.imul(i, 2_654_435_761).toString(36);
    expect(siteFailures(site(page(`${GOOD_BODY}<!-- ${noise} -->`)))).toEqual([
      expect.stringMatching(
        new RegExp(`^HTML, CSS and JS weigh \\d+ bytes gzipped, over ${TEXT_BUDGET}\\.$`),
      ),
    ]);
  });
});

describe("contrastRatio", () => {
  it("gives black on white 21 and a colour on itself 1, either way round", () => {
    expect(contrastRatio("#000000", "#FFFFFF")).toBeCloseTo(21, 5);
    expect(contrastRatio("#FFFFFF", "#000000")).toBeCloseTo(21, 5);
    expect(contrastRatio("#C4361A", "#C4361A")).toBe(1);
  });
});
