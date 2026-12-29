// @vitest-environment happy-dom
import { afterEach, describe, expect, it, vi } from "vitest";
import { framed, startingAt } from "./framed.ts";

afterEach(() => vi.restoreAllMocks());

/** What a frame draws of `text`, read as it reads it, and what stands in front of it. */
function drawn(text: string) {
  const html = framed(text) ?? "";
  const page = new DOMParser().parseFromString(html, "text/html");
  const [policy] = page.querySelectorAll("meta");
  return { html, page, policy: policy?.getAttribute("content") };
}

const given = "http://localhost/notebook/b.html";
/** The address of the one file there is to link to. */
const hrefOf = (href: string) => new Map([["b.html", given]]).get(href);
const site = "https://e.example/";
/** The address of the one site there is to link to. */
const siteOf = (href: string) => new Map([["//e.example", site]]).get(href);
/** What a frame draws of `text`, with links to those. */
const withLinks = (text: string) =>
  new DOMParser().parseFromString(framed(text, undefined, hrefOf, siteOf) ?? "", "text/html");

const own = "http://localhost/x/1";

/** What a frame draws of `text` once the app wrote a link into its first paragraph, in `frame` or none. */
function withOurs(text: string, frame: string | null = null, more: Record<string, string> = {}) {
  const named: Record<string, string> = frame === null ? {} : { target: frame };
  const into = (page: Document) => {
    const place = page.querySelector("p");
    return () => {
      const link = page.createElement("a");
      const all = Object.entries({ href: own, ...named, ...more });
      for (const [name, value] of all) link.setAttribute(name, value);
      link.append("ours");
      place?.append(link);
      return place !== null;
    };
  };
  const style = "<style>@layer x { a { color: red !important } }</style>";
  const ours = { style, links: [{ href: own, frame }], into };
  const html = framed(text, undefined, hrefOf, siteOf, ours) ?? "";
  return new DOMParser().parseFromString(html, "text/html");
}
const LINK = `<a href="${own}">ours</a>`;

const unreadable = () => {
  throw new TypeError("not a function");
};

const isDrawnWith = (length: number) =>
  framed(`<img src="data:image/png,${"x".repeat(length)}">`) !== undefined;

// What a real browser asks for and opens is tests/e2e/task-files.spec.ts's to say.
describe("a page to be framed", () => {
  it("has our policy in front of its own, and keeps its words, styles and written-in pictures", () => {
    const { html, page, policy } = drawn(
      `<!doctype html><html lang="nl"><head><meta http-equiv="Content-Security-Policy" content="img-src *">` +
        `<style>p { color: red }</style></head><body class="b"><p>Hi <img src="data:image/png,x"></p>` +
        `<svg><image href="data:image/png,y"/></svg></body></html>`,
    );
    expect(html.startsWith('<!doctype html><meta http-equiv="Content-Security-Policy"')).toBe(true);
    expect(policy).toBe("default-src 'none'; style-src 'unsafe-inline'; img-src data:");
    expect(page.querySelector("style")?.textContent).toBe("p { color: red }");
    expect(page.querySelector("p")?.innerHTML).toBe('Hi <img src="data:image/png,x">');
    expect(page.querySelector("image")?.getAttribute("href")).toBe("data:image/png,y");
  });

  it("may hold 10 MB of pictures written into it, and no more", () => {
    // It also stops at a time, which a busy computer would reach first.
    vi.spyOn(performance, "now").mockReturnValue(0);
    const most = 10 * 1024 * 1024;
    expect([isDrawnWith(most - 1000), isDrawnWith(most)]).toEqual([true, false]);
  });

  it("has nothing left that loads or opens an address, but keeps links to places in it", () => {
    const { page } = drawn(
      `<base href="//e.example"><link rel="prerender" href="//e.example"><script>x</script>` +
        `<iframe srcdoc="x"></iframe><object data="x"></object><embed src="x">` +
        `<a href="https://e.example">out</a><a href="#in">in</a><a href=" #x">odd</a>` +
        `<a href="data:image/svg+xml,x">data</a><a href="javascript:x">js</a>`,
    );
    const left = [...page.querySelectorAll("base, link, script, iframe, object, embed")];
    // The base is ours, and so is the empty frame.
    expect(left.map((e) => e.outerHTML)).toEqual([
      '<base href="about:srcdoc" target="_self">',
      '<iframe hidden=""></iframe>',
    ]);
    expect([...page.querySelectorAll("a")].map((a) => a.getAttribute("href"))).toEqual([
      null,
      "#in",
      null,
      null,
      null,
    ]);
  });

  it("holds one frame, ours, whatever the page's last words leave open", () => {
    const pages = [
      "<p>Hi</p>",
      "<iframe hidden></iframe><iframe src=x></iframe><p>Hi</p>",
      "<iframe hidden src=x></iframe>",
      "<!-- Hi",
      "<p>Hi</p><textarea>there",
    ].map((text) => drawn(text).page);
    expect(pages.map((page) => page.querySelectorAll("iframe").length)).toEqual([1, 1, 1, 1, 1]);
    expect(pages.at(-1)?.querySelector("textarea")?.textContent).toBe("there");
  });

  it("isn't drawn where it can't be read", () => {
    expect(framed("<p>Hi</p><img src=x>", unreadable)).toBeUndefined();
  });

  it("starts where its link to an address is, with nothing of the page's own changed", () => {
    const html = String(framed(`<p>Hi</p><a href="b.html">b</a>`, undefined, hrefOf));
    const [before, rule, after] = startingAt(html, given).split(/(<style>[^<]*<\/style>)/);
    expect(rule).toContain("scroll-initial-target: nearest");
    expect(`${before}${after}`).toBe(html);
    expect(startingAt("<p>not ours</p>", given)).toBe("<p>not ours</p>");
  });

  it("keeps a link that is given an address, with nothing that would take it elsewhere", () => {
    const page = withLinks(
      `<a href="b.html" target="_top" ping="//e.example" download>b</a>` +
        `<map><area href="b.html" target="_blank"></map>` +
        `<svg><a href="b.html" xlink:href="//e.example" target="_top"><rect/></a></svg>` +
        `<a href="c.html">c</a><a href="//d.example" target="_top">out</a><a href="#in">in</a>` +
        `<math href="b.html"></math><svg><image href="b.html"/></svg>`,
    );
    const all = [...page.querySelectorAll("a, area, math, image")];
    const addresses = [given, given, given, null, null, "#in", null, null];
    expect(all.map((one) => one.getAttribute("href"))).toEqual(addresses);
    const kept = [...page.querySelectorAll(`[href="${given}"]`)];
    expect(kept.flatMap((one) => one.getAttributeNames())).toEqual(["href", "href", "href"]);
  });

  it("takes what would lead elsewhere off a link that has a given address already", () => {
    const page = withLinks(
      `<a href="b.html">b</a><a href="${given}" target="_top">b</a>` +
        `<svg><image href="${given}"/></svg>`,
    );
    expect(page.querySelector("image")?.hasAttribute("href")).toBe(false);
    const links = [...page.querySelectorAll("a")];
    expect(links.map((one) => one.outerHTML)).toEqual([
      `<a href="${given}">b</a>`,
      `<a href="${given}">b</a>`,
    ]);
  });

  it("has a link to a site open a tab of its own, which it can say nothing else about", () => {
    const text =
      `<a href="//e.example" target="_top" rel="opener" ping="/p" download>out</a>` +
      `<a href="${site}" target="name" referrerpolicy="unsafe-url" attributionsrc="/s">out</a>` +
      `<map><area href="//e.example"></map><svg><a href="//e.example" target="_parent"></a></svg>` +
      `<a href="b.html" target="_blank">b</a><a href="javascript:x">js</a>`;
    const page = withLinks(text);
    const links = [...page.querySelectorAll("a, area")].map((one) =>
      Object.fromEntries([...one.attributes].map(({ name, value }) => [name, value])),
    );
    const out = { href: site, target: "_blank", rel: "noopener noreferrer" };
    expect(links).toEqual([out, out, out, out, { href: given }, {}]);
  });

  it("has what the app writes into it, and the app's style ahead of the page's", () => {
    const page = withOurs("<style>a { color: blue }</style><p>Hi </p>");
    expect(page.querySelector("p")?.innerHTML).toBe(`Hi ${LINK}`);
    const styles = [...page.querySelectorAll("style")].map((one) => one.textContent);
    expect(styles).toEqual(["@layer x { a { color: red !important } }", "a { color: blue }"]);
  });

  it("closes off what the app writes as it does the page's own", () => {
    const page = withOurs("<p></p>", null, { ping: "/p", download: "", target: "_top" });
    expect(page.querySelector("p")?.innerHTML).toBe(LINK);
    expect(withOurs("<p></p>", null, { href: "/other" }).querySelector("p")?.innerHTML).toBe(
      "<a>ours</a>",
    );
  });

  it.each([
    "<p>Hi</p>",
    "<p>Hi</p><!-- ",
    "<p>Hi</p><textarea>there",
    '<p>Hi</p><iframe name="f-0"></iframe>',
  ])("ends in a frame for each link of the app's that goes to one, after %s", (text) => {
    const page = withOurs(text, "f-0");
    const frames = [...page.querySelectorAll("iframe")];
    expect(frames.map(({ name, srcdoc }) => [name, srcdoc])).toEqual([
      ["f-0", "<iframe></iframe>"],
      ["", ""],
    ]);
    expect(page.querySelector<HTMLAnchorElement>("p a")?.target).toBe("f-0");
  });

  it("takes the address of a link of the app's off one of the page's own", () => {
    const page = withOurs(`<p></p><a href="${own}">copy</a>`);
    expect([...page.querySelectorAll("a")].map((one) => one.outerHTML)).toEqual([
      LINK,
      "<a>copy</a>",
    ]);
  });
});
