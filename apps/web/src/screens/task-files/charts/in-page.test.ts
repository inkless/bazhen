// @vitest-environment happy-dom
import type { PageDecision } from "@bazhen/protocol/web";
import { afterEach, describe, expect, it, vi } from "vitest";
import { framed } from "../framed.ts";
import { marksOf } from "../marks.ts";
import { type ChartInPage, chartsIn } from "./in-page.ts";

afterEach(() => vi.unstubAllGlobals());

const given = "http://localhost/notebook/b.html";
const hrefOf = (href: string) => (href === "b.html" ? given : undefined);

const DRAWN = {
  src: "data:image/word.0.",
  width: 200,
  height: 100,
  says: 'Flowchart: "A", <b>',
  href: "http://localhost/chart/word/1",
} satisfies ChartInPage;

/** Has each page that is read from here on be as `change` leaves it. */
function readWith(change: (page: Document) => unknown) {
  class Reads extends DOMParser {
    override parseFromString(...of: Parameters<DOMParser["parseFromString"]>) {
      const page = super.parseFromString(...of);
      change(page);
      return page;
    }
  }
  vi.stubGlobal("DOMParser", Reads);
}

/** The one decision of a page, and what it offers. */
const WAY: PageDecision = {
  number: 1,
  question: "Which way?",
  shown: "shown-1",
  options: ["Left", "Right"].map((label) => ({ label, why: null, recommended: false })),
};

/** What a frame draws of `text` with each of its charts as `chart`, and the texts it asked for. */
function withCharts(
  text: string,
  chart: ChartInPage | undefined = DRAWN,
  decisions: readonly PageDecision[] = [],
) {
  const asked: string[] = [];
  const marks = marksOf(decisions, "1-2", false);
  const charts = chartsIn([{ href: DRAWN.href, frame: null }], (written) => {
    asked.push(written);
    return chart;
  });
  const html = framed(text, undefined, hrefOf, undefined, marks.ours, charts);
  const page = new DOMParser().parseFromString(html ?? "", "text/html");
  const all = (selector: string) => [...page.querySelectorAll(selector)];
  /** What is pressed by each link that `selector` finds: a decision's number, or an option of one. */
  const pressed = (selector: string) =>
    all(selector).map((link) => {
      const press = marks.presses.get(link.getAttribute("href") ?? "");
      return press?.is === "option" ? press.label : press?.number;
    });
  return { asked, html, page, all, pressed };
}

describe("a chart of a page to be framed", () => {
  it("is asked for by its text, as it was written, and stays that text until it is drawn", () => {
    const text =
      '<pre class="a mermaid">flowchart LR\n A[one<br>two] --&gt; B</pre><pre>pie</pre>' +
      '<p class="mermaid">pie</p>';
    const asked: string[] = [];
    const charts = chartsIn([], (written) => {
      asked.push(written);
      return undefined;
    });
    const html = framed(text, undefined, undefined, undefined, charts);
    expect(asked).toEqual(["flowchart LR\n A[one<br/>two] --> B"]);
    expect(html).toBe(framed(text));
  });

  it("is a picture that a press takes to the app, with its text folded under it", () => {
    const { all } = withCharts('<pre id="flow" class="mermaid">a &lt;b&gt;</pre>');
    const [image] = all("figure#flow a[href='http://localhost/chart/word/1'] > img");
    expect(image?.getAttribute("src")).toBe("data:image/word.0.");
    expect(image?.getAttribute("alt")).toBe('Flowchart: "A", <b>');
    expect(all("details:not([open]) > pre").map((pre) => pre.textContent)).toEqual(["a <b>"]);
    expect(all("b, .mermaid")).toEqual([]);
  });

  it("is its text where it couldn't be drawn, with why before it and its mistake marked", () => {
    const { all } = withCharts('<pre class="mermaid">pie\n <i>b\nc</i></pre>', {
      why: "It has <a> mistake",
      line: 2,
    });
    expect(all("p").map((p) => p.textContent)).toEqual(["It has <a> mistake"]);
    expect(all("p + pre.mermaid").map((pre) => pre.textContent)).toEqual(["pie\n b\nc"]);
    expect(all("mark").map((mark) => mark.textContent)).toEqual([" b\n"]);
    expect(all("a, i, img")).toEqual([]);
  });

  it.each([
    ["", true],
    ["<style>@media (prefers-color-scheme: dark) { p { color: red } }</style>", true],
    ["<style>:root{color-scheme:light dark}</style>", false],
    ['<style media="screen">a{} html { color-scheme : dark }</style>', false],
    ['<meta name="Color-Scheme" content="light dark">', false],
    ['<div style="color-scheme: dark"></div>', false],
  ])("is light in a page that names no scheme of its own: %s", (names, isLight) => {
    const [image] = withCharts(`${names}<pre class="mermaid">pie</pre>`).all("figure img");
    expect(image?.getAttribute("style")?.includes("color-scheme: light !important")).toBe(isLight);
  });

  it("is one where another is in it, and one that never ends", () => {
    const inside = '<pre class="mermaid">a<div><pre class="mermaid">b</pre></div></pre>';
    expect(withCharts(inside).asked).toEqual(["ab"]);
    expect(withCharts("<p>x</p><pre class=mermaid>pie").asked).toEqual(["pie"]);
  });

  it("is read without what is taken out of a page, and isn't looked for in that", () => {
    const text = "a<script>1</script>b<svg><animate>2</animate></svg>";
    const { asked, all } = withCharts(
      `<object><pre class="mermaid">c</pre></object><pre class="mermaid">${text}</pre>`,
    );
    expect(asked).toEqual(["ab"]);
    expect(all("details > pre").map((pre) => pre.textContent)).toEqual(["ab"]);
  });

  it("isn't made by the words of another, nor by a page that writes our picture itself", () => {
    const words = '&lt;pre class="mermaid"&gt;b&lt;/pre&gt;&lt;script&gt;1&lt;/script&gt;';
    const { asked, all } = withCharts(`<pre class="mermaid">${words}</pre>`);
    expect([asked.length, all("figure").length, all("script").length]).toEqual([1, 1, 0]);
    const forged = '<figure><a href="http://localhost/chart/word/1"><img src="x"></a></figure>';
    expect(withCharts(forged).all("[href]:not(base)")).toEqual([]);
  });

  it("leaves the page closed off, whatever stands around it", () => {
    const { html, page, all } = withCharts(
      '<a href="b.html"><pre class="mermaid" onclick="x()">a</pre></a><script>1</script>' +
        '<button><pre class="mermaid">b</pre></button><svg><foreignObject><pre class="mermaid">c</pre>',
    );
    expect(all("script, [onclick]")).toEqual([]);
    const links = all("a[href]").map((link) => link.getAttribute("href"));
    expect(new Set(links)).toEqual(new Set([given, "http://localhost/chart/word/1"]));
    expect(all("img")).toHaveLength(3);
    // What is handed out has nothing left to take when it is read once more.
    expect(html).toMatch(/^<!doctype html><meta http-equiv="Content-Security-Policy"/);
    expect(page.querySelectorAll("iframe")).toHaveLength(1);
  });

  it("is its text however many lines that has", () => {
    const text = "a\n".repeat(200_000);
    const { all } = withCharts(`<pre class="mermaid">b\n${text}</pre>`, { why: "Why", line: 2 });
    expect(all("pre").map((pre) => pre.textContent === `b\n${text}`)).toEqual([true]);
    expect(all("mark").map((mark) => mark.textContent)).toEqual(["a\n"]);
    const whole = withCharts(`<pre class="mermaid">${text}</pre>`, { why: "Why", line: null });
    expect(whole.all("pre").map((pre) => pre.textContent === text)).toEqual([true]);
    expect(whole.all("mark")).toEqual([]);
  });

  it.each(["createElement", "importNode"])(
    "is drawn in a page that has something else by the name %s",
    (name) => {
      readWith((page) => Object.defineProperty(page, name, { value: page.body }));
      const texts = withCharts('<pre class="mermaid">a</pre>', { why: "Why", line: 1 });
      expect([texts.asked, texts.all("mark").length]).toEqual([["a"], 1]);
      expect(withCharts('<pre class="mermaid">a</pre>').all("figure img")).toHaveLength(1);
    },
  );

  it("is drawn in a form that has a field by the name of what is asked of a chart", () => {
    readWith(({ forms }) => {
      for (const form of forms) Object.defineProperty(form, "closest", { value: form });
    });
    const { all } = withCharts('<form><pre class="mermaid">a</pre></form>');
    expect(all("form > figure img")).toHaveLength(1);
  });

  it("has nothing of the app's own put into its code, nor of the page's styles on it", () => {
    const asks = '<p>Which way?</p><pre class="mermaid">a</pre>';
    const { all, asked, pressed } = withCharts(
      `<div data-decision="Which way?">${asks}</div>`,
      DRAWN,
      [WAY],
    );
    expect([asked, all("details > pre").map((pre) => pre.textContent)]).toEqual([["a"], ["a"]]);
    expect(all("summary").map((one) => one.textContent)).toEqual(["Show code"]);
    expect(pressed("div[data-decision] > a")).toEqual([1]);
    const styles = all("figure, figure > div, figure a, figure img").map((one) =>
      one.getAttribute("style"),
    );
    expect(styles).toHaveLength(4);
    for (const style of styles) expect(style).toMatch(/^all: unset !important; /);
    // What the page's styles put around it stays in its box, and takes no click elsewhere.
    expect(styles[0]).toContain("contain: paint !important");
  });

  it.each([
    ["drawn", DRAWN, "figure img"],
    ["its text", { why: "Why", line: 1 }, "mark"],
  ] as const)(
    "keeps the mark of a decision or an option it is itself, where it is %s",
    (_, chart, part) => {
      const { all, asked, pressed } = withCharts(
        '<pre class="mermaid" data-decision="Which way?">a</pre>' +
          '<pre class="mermaid" data-option="Left">b</pre><p data-option="Right">c</p>',
        chart,
        [WAY],
      );
      // Neither the number nor a ring is part of what it is written as.
      expect(asked).toEqual(["a", "b"]);
      expect(all(`pre[data-decision] ${part}, pre[data-option] ${part}`)).toHaveLength(2);
      expect(pressed("pre[data-decision] > a")).toEqual([1]);
      expect(pressed("pre[data-option] > a, p[data-option] > a")).toEqual(["Left", "Right"]);
    },
  );

  it("is pressed as itself in an option, whose ring picks that", () => {
    const { page, all, pressed } = withCharts(
      '<h2 data-decision="Which way?">Which way?</h2>' +
        '<div data-option="Left"><h3>Left</h3><pre class="mermaid">a</pre></div>' +
        '<div data-option="Right"><h3>Right</h3></div>',
      DRAWN,
      [WAY],
    );
    expect(pressed("[data-option] h3 a")).toEqual(["Left", "Right"]);
    const kinds = all("[data-option] h3 a").map((ring) => ring.getAttribute("data-bz-1-2"));
    expect(kinds).toEqual(["option option-1-1 ring", "option option-1-2 whole"]);
    expect(page.querySelectorAll("[data-option] figure a[href$='/chart/word/1']")).toHaveLength(1);
  });

  it.each(["grid", "contents"])(
    "leaves an option laid out as %s its ring, if it is first in it",
    (layout) => {
      const { all, pressed } = withCharts(
        `<style>.o { display: ${layout} }</style><h2 data-decision="Which way?">Which way?</h2>` +
          '<div class="o" data-option="Left"><pre class="mermaid">a</pre><p>l</p></div>' +
          '<div class="o" data-option="Right"><pre class="mermaid">b</pre><p>r</p></div>',
        DRAWN,
        [WAY],
      );
      expect(pressed("[data-option] a[aria-label^='Pick']")).toEqual(["Left", "Right"]);
      expect(all("[data-option] figure img")).toHaveLength(2);
    },
  );

  it("has its press go to the app, not to a tab", () => {
    const { all } = withCharts('<pre class="mermaid">a</pre>');
    expect(all("figure a:not([target], [rel])")).toHaveLength(1);
  });

  it("isn't looked for in a page that would hold the app up", () => {
    const many = Array.from({ length: 501 }, (_, i) => `a${i}`).join(" ");
    expect(withCharts(`<p ${many}></p><pre class="mermaid">a</pre>`)).toMatchObject({
      asked: [],
      html: undefined,
    });
  });
});
