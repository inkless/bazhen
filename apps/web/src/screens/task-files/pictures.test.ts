// @vitest-environment happy-dom
import { act, createElement } from "react";
import { type Root, createRoot } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { destinationOf } from "../../shell/addresses.ts";
import { fakeSubjects } from "../../subjects/subjects.fixture.ts";
import type { FolderFile } from "../../subjects/task-files.ts";
import { readMarkdown } from "./page.ts";
import { type InPages, filled, marked, picturesOf, usePictures } from "./pictures.ts";
import { fileAt } from "./task-files.fixture.ts";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const MB = 1024 * 1024;

/** The size of each image the browser is asked to read, in turn; one with none is damaged. */
let sizes: (readonly [number, number] | undefined)[] = [];
class Read extends Image {
  constructor() {
    super();
    const size = sizes.shift();
    Object.defineProperties(this, {
      naturalWidth: { value: size?.[0] },
      naturalHeight: { value: size?.[1] },
    });
    queueMicrotask(() => this.dispatchEvent(new Event(size === undefined ? "error" : "load")));
  }
}

const roots: Root[] = [];
beforeEach(() => {
  sizes = [];
  vi.stubGlobal("Image", Read);
});
afterEach(() => {
  for (const root of roots.splice(0)) act(() => root.unmount());
  vi.unstubAllGlobals();
  vi.useRealTimers();
  vi.restoreAllMocks();
});

const gif = (bytes = 6) => new Blob(["GIF89a".padEnd(bytes, "x")]);
type Props = {
  files: readonly FolderFile[];
  wanted: ReadonlyMap<string, number>;
  areListed?: boolean;
};

/** Draws the pictures `usePictures` gives, each file read answered by the next of `replies`. */
function pictures(...replies: unknown[]) {
  const fake = fakeSubjects(() => replies.shift());
  const root = createRoot(document.createElement("div"));
  roots.push(root);
  let last: { pictures: InPages; areRead: boolean } | undefined;
  const Probe = ({ files, wanted, areListed }: Props) => {
    last = usePictures(files, wanted, areListed);
    return null;
  };
  const draw = (props: Props) =>
    act(async () => root.render(createElement(fake.Provide, null, createElement(Probe, props))));
  const asked = () => fake.sent.filter((sent) => sent.type === "file").length;
  const imageOf = (path: string) => {
    const picture = last?.pictures.get(path);
    return picture?.is === "shown" ? picture.image : undefined;
  };
  const are = () => [...(last?.pictures ?? [])].map(([path, { is }]) => `${path} ${is}`);
  return { draw, asked, are, isDone: () => last?.areRead, imageOf };
}
const once = (...paths: string[]) => new Map(paths.map((path) => [path, 1]));

describe("the pictures of a page", () => {
  it("are those that shows them, and why the others aren't", async () => {
    sizes = [[2, 1], undefined, [10_000, 5_001]];
    const files = ["a", "b", "c", "d"].map((path) => fileAt(path));
    const refused = Promise.reject(new Error("no answer"));
    refused.catch(() => undefined);
    const { draw, are, isDone } = pictures(gif(), gif(), gif(), "text", refused);
    await draw({ files: [...files, fileAt("e")], wanted: once("a", "b", "c", "d", "e", "gone") });
    expect(are()).toEqual([
      "a shown",
      "b damaged",
      "c too-large",
      "d not-picture",
      "e unread",
      "gone elsewhere",
    ]);
    expect(isDone()).toBe(true);
  });

  it("are still to come while the files elsewhere are looked for", async () => {
    sizes = [[1, 1]];
    const { draw, are, isDone } = pictures(gif());
    const props = { files: [fileAt("a")], wanted: once("a", "far") };
    await draw({ ...props, areListed: false });
    expect([are(), isDone()]).toEqual([["a shown"], false]);
    await draw({ ...props, areListed: true });
    expect([are(), isDone()]).toEqual([["a shown", "far elsewhere"], true]);
  });

  it("are shown in the page's order until they are too many, and no more are asked for", async () => {
    sizes = Array.from({ length: 60 }, () => [1, 1]);
    const paths = Array.from({ length: 52 }, (_, i) => `p${i}`);
    const { draw, are, asked } = pictures(...paths.map(() => gif()));
    await draw({ files: paths.map((path) => fileAt(path)), wanted: once(...paths) });
    expect(are().slice(48)).toEqual(["p48 shown", "p49 shown", "p50 too-large", "p51 too-large"]);
    expect(asked()).toBe(50);
  });

  it("are shown until their bytes are too many, each use counted, even one that grew since", async () => {
    sizes = [
      [1, 1],
      [1, 1],
      [1, 1],
    ];
    const files = [fileAt("a", { bytes: 9 * MB }), fileAt("b", { bytes: 3 * MB }), fileAt("c")];
    const first = pictures(gif(9 * MB), gif());
    await first.draw({
      files,
      wanted: new Map([
        ["a", 2],
        ["b", 1],
        ["c", 1],
      ]),
    });
    expect([first.are(), first.asked()]).toEqual([["a shown", "b too-large", "c too-large"], 1]);
    const grew = pictures(gif(9 * MB), gif(9 * MB));
    await grew.draw({
      files: [fileAt("a"), fileAt("b")],
      wanted: new Map([
        ["a", 2],
        ["b", 1],
      ]),
    });
    expect(grew.are()).toEqual(["a shown", "b too-large"]);
    const often = pictures(gif(9 * MB));
    await often.draw({ files, wanted: new Map([["a", 3]]) });
    expect([often.are(), often.asked()]).toEqual([["a too-large"], 0]);
  });

  it("are shown until their pixels are too many", async () => {
    sizes = [
      [8_000, 6_000],
      [8_000, 6_000],
      [2_000, 2_001],
      [1, 1],
    ];
    const paths = ["a", "b", "c", "d"];
    const { draw, are, asked } = pictures(...paths.map(() => gif()));
    await draw({ files: paths.map((path) => fileAt(path)), wanted: once(...paths) });
    expect(are()).toEqual(["a shown", "b shown", "c too-large", "d too-large"]);
    expect(asked()).toBe(3);
  });

  it("are read again only where the list says one was written to, and freed once replaced", async () => {
    sizes = [
      [1, 1],
      [2, 2],
      [3, 3],
    ];
    const freed = vi.spyOn(URL, "revokeObjectURL");
    const [a, b] = [fileAt("a"), fileAt("b")];
    const { draw, asked, imageOf } = pictures(gif(), gif(), gif());
    const wanted = once("a", "b");
    await draw({ files: [a, b], wanted });
    const old = imageOf("b")?.src;
    await draw({ files: [{ ...a }, { ...b, modifiedAt: "2026-12-20T11:00:00.000Z" }], wanted });
    expect([asked(), imageOf("a")?.naturalWidth, imageOf("b")?.naturalWidth]).toEqual([3, 1, 3]);
    expect(freed.mock.calls).toEqual([[old]]);
    for (const root of roots.splice(0)) act(() => root.unmount());
    expect(freed).toHaveBeenCalledTimes(3);
  });
});

const has = (path: string) => ["a.png", "docs/b.png"].includes(path);
const srcs = (html: string) =>
  [...new DOMParser().parseFromString(html, "text/html").querySelectorAll("img")].map((image) => [
    image.getAttribute("src"),
    image.getAttribute("srcset"),
  ]);
const made = <T>(page: T | undefined): T => {
  if (page === undefined) throw new Error("it isn't drawn");
  return page;
};

describe("a picture of a page", () => {
  it("is asked for again every 15 s while it can't be read, and no more once it is", async () => {
    vi.useFakeTimers();
    sizes = [[1, 1]];
    const refused = Promise.reject(new Error("no answer"));
    refused.catch(() => undefined);
    const { draw, are, asked } = pictures(refused, gif());
    await draw({ files: [fileAt("a")], wanted: once("a") });
    expect([are(), asked()]).toEqual([["a unread"], 1]);
    await act(() => vi.advanceTimersByTimeAsync(15_000));
    expect([are(), asked()]).toEqual([["a shown"], 2]);
    await act(() => vi.advanceTimersByTimeAsync(30_000));
    expect(asked()).toBe(2);
  });

  it("isn't kept in memory where it can't be shown", async () => {
    sizes = [undefined, [1, 1]];
    const freed = vi.spyOn(URL, "revokeObjectURL");
    const { draw, are } = pictures(gif(), gif());
    await draw({ files: [fileAt("a"), fileAt("b")], wanted: once("a", "b") });
    expect([are(), freed.mock.calls.length]).toEqual([["a damaged", "b shown"], 1]);
  });
});

describe("picturesOf", () => {
  it("finds each picture of the folder wherever in the page it stands, and how often", () => {
    const text =
      "![x](a.png)\n\n- [![y](../b.png)](https://a.example)\n\n|h|\n|-|\n|![z](a%20b.png)|\n\n" +
      "![again](a.png) ![out](https://a.example/c.png) ![up](../../d.png)\n";
    const page = made(readMarkdown(text));
    expect([...picturesOf(page, "docs/plan.md")]).toEqual([
      ["docs/a.png", 2],
      ["b.png", 1],
      ["docs/a b.png", 1],
    ]);
  });
});

describe("a page for a frame", () => {
  it("has each picture of the folder written in, and what it can't show left empty", () => {
    const text =
      '<picture><source srcset="x.webp"><img src="b.png" srcset="b2.png 2x"></picture>' +
      '<img src="../a.png"><img src="b.png"><img src="gone.png"><img src="https://a.example/c.png">';
    const page = made(marked(text, "docs/x.html", has));
    expect([...page.wanted]).toEqual([
      ["docs/b.png", 2],
      ["a.png", 1],
    ]);
    const html = filled(page, new Map([["docs/b.png", "data:image/png;base64,AA=="]]));
    expect(srcs(html)).toEqual([
      ["data:image/png;base64,AA==", null],
      ["data:,", null],
      ["data:image/png;base64,AA==", null],
      ["gone.png", null],
      ["https://a.example/c.png", null],
    ]);
    expect(html).not.toContain("<source");
  });

  it("takes nothing the file says for one of its marks", () => {
    const page = made(marked('<img src="a.png"><p>data:image/1-2-3-4.0.</p>', "x.html", has));
    const html = filled(page, new Map([["a.png", "data:image/png;base64,AA=="]]));
    expect(html).toContain("<p>data:image/1-2-3-4.0.</p>");
    expect(srcs(html)).toEqual([["data:image/png;base64,AA==", null]]);
  });

  it("tells two charts that are written the same apart", () => {
    const blob = new Blob(["<svg/>"], { type: "image/svg+xml" });
    const about = { is: "drawn", kind: "pie", words: "", written: 9, url: "blob:1" } as const;
    const seen = [1, 2].map(() => ({ ...about, blob, width: 9, height: 9, free: () => {} }));
    const text = '<pre class="mermaid">pie</pre>'.repeat(2);
    const page = made(marked(text, "x.html", has, undefined, undefined, [], "word", false, seen));
    const names = [...page.charts.values()].map(({ name }) => name);
    expect([names.length, new Set(names).size]).toEqual([2, 2]);
  });

  it("has each of its charts as it was seen, by an address that goes with the page's own word", () => {
    const blob = new Blob(["<svg/>"], { type: "image/svg+xml" });
    const drawn = {
      is: "drawn",
      kind: "pie",
      words: "One",
      written: 9,
      url: "blob:1",
      blob,
    } as const;
    const shown = { ...drawn, width: 90, height: 60, free: () => {} };
    const text = '<img src="a.png"><pre class="mermaid">pie</pre><pre class="mermaid">b\nc</pre>';
    const first = made(marked(text, "x.html", has, undefined, undefined, [], "word"));
    expect([first.texts, first.charts.size]).toEqual([["pie", "b\nc"], 0]);

    const seen = [shown, { is: "mistake", message: "Oh", line: 2 } as const];
    const page = made(marked(text, "x.html", has, undefined, undefined, [], "word", false, seen));
    const at = `${window.location.origin}/chart/word/1`;
    expect([...page.charts].map(([href, one]) => [href, one.shown])).toEqual([[at, shown]]);
    expect([...page.wanted.keys()]).toEqual(["a.png"]);
    const html = filled(page, new Map([[at, "data:image/svg+xml;base64,AA=="]]));
    expect(srcs(html)).toEqual([
      ["data:,", null],
      ["data:image/svg+xml;base64,AA==", null],
    ]);
    const { body } = new DOMParser().parseFromString(html, "text/html");
    expect(body.querySelector(`a[href="${at}"] img`)?.getAttribute("alt")).toBe("Pie chart: One");
    expect(body.querySelector("p")?.textContent).toBe("The chart has a mistake in line 2: Oh");
    expect(body.querySelector("mark")?.textContent).toBe("c");
  });

  it("has the number of a decision in the page's own words, not in what a chart comes with", () => {
    const blob = new Blob(["<svg/>"], { type: "image/svg+xml" });
    const about = { is: "drawn", kind: "pie", words: "", written: 9, url: "blob:1" } as const;
    const seen = [{ ...about, blob, width: 9, height: 9, free: () => {} }];
    const asks = [{ number: 1, question: "Go?", shown: "1", options: [] }];
    const text = '<div data-decision="Go?"><p>Go?</p><pre class="mermaid">pie</pre></div>';
    const page = made(marked(text, "x.html", has, undefined, undefined, asks, "word", false, seen));
    const { body } = new DOMParser().parseFromString(page.html, "text/html");
    expect(body.querySelector("summary")?.textContent).toBe("Show code");
    expect(body.querySelectorAll('div > a[aria-label^="Decision 1"]')).toHaveLength(1);
  });

  it("has a link to a site, and to a page of the app by its whole address, which opens in place", () => {
    const { origin } = window.location;
    const hrefs = [
      "https://a.example/b c",
      `${origin.toUpperCase()}/settings#keys`,
      `${origin}/v1/files/x`,
      `${origin}/v1/tasks`,
      "/settings",
      "//a.example",
      "ftp://a.example",
      `https://a.example/${"x".repeat(2048)}`,
    ];
    const text = hrefs.map((href) => `<a href="${href}">x</a>`).join("");
    const to = (address: string) => destinationOf(address, { origin, served: null });
    const page = made(marked(text, "x.html", has, undefined, to));
    const links = new DOMParser().parseFromString(page.html, "text/html").querySelectorAll("a");
    expect([...links].map((a) => [a.getAttribute("href"), a.matches("[target=_blank]")])).toEqual([
      ["https://a.example/b%20c", true],
      [`${origin}/settings`, false],
      [`${origin}/notebook/x`, false],
      ...hrefs.slice(3).map(() => [null, false]),
    ]);
    expect([...page.links]).toEqual([
      [`${origin}/settings`, { name: "settings" }],
      [`${origin}/notebook/x`, { name: "notebook-file", path: "x" }],
    ]);
  });
});
