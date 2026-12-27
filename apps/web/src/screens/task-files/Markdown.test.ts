// @vitest-environment happy-dom
import { act, createElement } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, describe, expect, it, vi } from "vitest";
import { Markdown } from "./Markdown.tsx";
import { readMarkdown } from "./page.ts";
import { type InPage, type InPages, PicturesContext } from "./pictures.ts";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

let unmount = () => {};
afterEach(() => unmount());

/** `text` drawn as the file `docs/plan.md` of a folder that has `docs/notes.md` too. */
function drawn(text: string, pictures: InPages = new Map()) {
  const page = readMarkdown(text);
  if (page === undefined) throw new Error("it isn't drawn");
  const element = document.createElement("div");
  const root = createRoot(element);
  const onHeading = vi.fn<(slug: string) => void>();
  act(() =>
    root.render(
      createElement(
        PicturesContext,
        { value: pictures },
        createElement(Markdown, {
          page,
          path: "docs/plan.md",
          idOf: (slug) => `h-${slug}`,
          routeTo: (path) =>
            path === "docs/notes.md" ? { name: "notebook-file", path } : undefined,
          onHeading,
        }),
      ),
    ),
  );
  unmount = () => act(() => root.unmount());
  const links = () =>
    [...element.querySelectorAll("a")].map((a) => [a.textContent, a.getAttribute("href")]);
  const html = () => element.querySelector(".md")?.innerHTML;
  return { element, links, html, onHeading };
}

/** An address of `length` characters. */
const at = (length: number) => "https://e.example/".padEnd(length, "a");

describe("Markdown", () => {
  it("draws each kind of part as an element of its own", () => {
    const { html } = drawn(
      "# T\n\na *b* **c** ~~d~~ `e<f` &amp; \\*  \ng\n\n> q\n\n3. x\n4. y\n\n---\n\n```sh\nls <a>\n```\n",
    );
    expect(html()).toBe(
      '<h2 data-level="1" id="h-t" tabindex="-1">T</h2>' +
        "<p>a <em>b</em> <strong>c</strong> <del>d</del> <code>e&lt;f</code> &amp; *<br>g</p>" +
        "<blockquote><p>q</p></blockquote>" +
        '<ol start="3"><li>x</li><li>y</li></ol>' +
        '<hr><pre class="md-block">ls &lt;a&gt;</pre>',
    );
  });

  it("says which steps are done, and draws a table's cells as they are aligned", () => {
    const { element } = drawn("- [x] one\n- [ ] two\n\n|a|b|\n|:-:|-|\n|1|`2`|\n");
    const texts = (selector: string) =>
      [...element.querySelectorAll(selector)].map((e) => e.textContent);
    expect(texts("li")).toEqual(["Done: one", "To do: two"]);
    expect(texts("th, td")).toEqual(["a", "b", "1", "2"]);
    expect(element.querySelector("td")?.getAttribute("data-align")).toBe("center");
  });

  it("shows HTML as it is written, however it is nested, and makes no element of it", () => {
    const hostile = [
      "<script>alert(1)</script>",
      "<img src=x onerror=alert(1)>",
      "<div><style>*{display:none}</style><iframe srcdoc='<script>alert(1)</script>'></iframe></div>",
      "<svg><a xlink:href='javascript:alert(1)'><set attributeName=href to=javascript:alert(1)></a></svg>",
      "<math><mtext><mglyph><style><img src=x onerror=alert(1)></style></mglyph></mtext></math>",
      "<!-- <b> -->",
      "<form action=//evil.example><button>x</button></form>",
    ];
    for (const html of hostile) {
      const nested = `${html}\n\nin a line ${html} of words\n\n- in a list ${html}\n\n> ${html}\n\n|a|\n|-|\n|${html}|\n`;
      const { element } = drawn(nested);
      const names = new Set([...element.querySelectorAll("*")].map(({ localName }) => localName));
      const own = "div p pre ul li blockquote table thead tbody tr th td".split(" ");
      expect([...names].filter((name) => !own.includes(name))).toEqual([]);
      expect(element.textContent?.split(html)).toHaveLength(6);
      unmount();
    }
  });

  it("links to http and https alone, whatever a scheme is hidden in", () => {
    const { links, element } = drawn(
      [
        "[ok](https://a.example/?a=1&amp;b=2)",
        "<http://b.example>",
        "[j](javascript:alert(1))",
        "[J](JaVaScRiPt:alert(1))",
        "[e](&#106;avascript:alert(1))",
        "[t](<java\tscript:alert(1)>)",
        "[c](&#x1;javascript:alert(1))",
        "[d](data:text/html;base64,PHNjcmlwdD4=)",
        "[r]",
        "<javascript:alert(1)>",
        "![p](javascript:alert(1))",
        "[![i](https://c.example/i.png)](javascript:alert(1))",
        "[v](//evil.example/x)",
        "<a@b.example>",
        "",
        "[r]: javascript:alert(1)",
      ].join("\n\n"),
    );
    expect(links()).toEqual([
      ["ok", "https://a.example/?a=1&b=2"],
      ["http://b.example", "http://b.example/"],
    ]);
    const [first] = element.querySelectorAll("a");
    expect([first?.target, first?.rel]).toEqual(["_blank", "noopener noreferrer"]);
  });

  it("goes in place to a page of this Bazhen that a whole address names", () => {
    const { origin } = window.location;
    const { element, links } = drawn(
      `[page](${origin}/tasks/LK-1) [file](${origin}/v1/files/a.html) [none](${origin}/v1/state)`,
    );
    expect(links()).toEqual([
      ["page", "/tasks/LK-1"],
      ["file", `${origin}/v1/files/a.html`],
    ]);
    expect([...element.querySelectorAll("a")].map(({ target }) => target)).toEqual(["", "_blank"]);
  });

  it("makes no link of an address too long to use again and again", () => {
    const { links, element } = drawn(`[a](${at(2048)}) [b](${at(2049)}) ![](${at(9999)})`);
    expect(links()).toEqual([["a", at(2048)]]);
    expect(element.querySelector(".md-picture")?.textContent).toBe(`Picture: ${at(2048)}`);
  });

  it("loads no picture, and says what one shows", () => {
    const { element } = drawn("![A *cart*](https://evil.example/x.png) ![](data:image/png,x)");
    expect(element.querySelector("img")).toBeNull();
    expect(element.textContent).toBe("Picture: A cart Picture: data:image/png,x");
  });

  it("shows a picture of the same folder, in a link too, and its words until it is read", () => {
    const text = "![A &amp; b](notes.md) [![c](notes.md)](https://a.example)";
    const image = Object.defineProperties(new Image(), {
      naturalWidth: { value: 30 },
      naturalHeight: { value: 20 },
    });
    const picture: InPage = { is: "shown", blob: new Blob([]), url: "blob:x", image };
    const { element, links } = drawn(text, new Map([["docs/notes.md", picture]]));
    const seen = [...element.querySelectorAll("img")].map(({ alt, src, width, height }) => [
      alt,
      src,
      width,
      height,
    ]);
    expect(seen).toEqual([
      ["A & b", "blob:x", 30, 20],
      ["c", "blob:x", 30, 20],
    ]);
    expect(links()).toEqual([["", "https://a.example/"]]);
    unmount();
    const coming = drawn(text);
    expect(coming.element.textContent).toBe("Picture: A & b Picture: c");
    expect(coming.element.querySelectorAll(".md-picture-coming")).toHaveLength(2);
  });

  it("says why it doesn't show a picture, and leads to it, but not from within another link", () => {
    const { links, element } = drawn(
      "![A &amp; b](notes.md) ![](notes.md) ![gone](x.png) [![c](notes.md)](https://a.example)",
      new Map([["docs/notes.md", { is: "damaged" }]]),
    );
    expect(element.textContent).toBe(
      "Picture: A & b (damaged) Picture: notes.md (damaged) Picture: gone Picture: c (damaged)",
    );
    expect(links()).toEqual([
      ["A & b", "/notebook/docs/notes.md"],
      ["notes.md", "/notebook/docs/notes.md"],
      ["Picture: c (damaged)", "https://a.example/"],
    ]);
    expect(element.querySelector("a a, img")).toBeNull();
  });

  it("leads to a file of the folder and a heading of the page, and nowhere else", () => {
    const { links, element, onHeading } = drawn(
      "# The end\n\n[n](notes.md#a) [up](../../notes.md) [none](gone.md) [h](#the-end) [no](#start)",
    );
    expect(links()).toEqual([["n", "/notebook/docs/notes.md"]]);
    const buttons = [...element.querySelectorAll("button")];
    expect(buttons.map((b) => b.textContent)).toEqual(["h"]);
    act(() => buttons[0]?.click());
    expect(onHeading.mock.calls).toEqual([["the-end"]]);
  });

  it("draws lists within each other only so far, and the rest as it is written", () => {
    const deep = Array.from({ length: 60 }, (_, i) => `${"  ".repeat(i)}- ${i}`).join("\n");
    const { element } = drawn(deep);
    expect(element.querySelectorAll("li").length).toBeLessThan(30);
    expect(element.textContent).toContain("- 59");
  });
});
