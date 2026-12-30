import { describe, expect, it } from "vitest";
import { isPlaced, marked, markedName } from "./marks.ts";

/** `text` with what is marked for `find` in brackets. */
const drawn = (text: string, find: string) =>
  marked(text, find)
    .map((part) => (part.isFound ? `[${part.text}]` : part.text))
    .join("");

/** `name` with what is marked for `find` in brackets. */
const drawnName = (name: string, find: string) =>
  markedName(name, find)
    .map((part) => (part.isFound ? `[${part.text}]` : part.text))
    .join("");

describe("markedName", () => {
  it("marks the words of a name whatever stands between them, a word's start before its middle", () => {
    expect(drawnName("Page-check.html", "page check")).toBe("[Page-check].html");
    expect(drawnName("page-check.html", "pagecheck")).toBe("[page-check].html");
    expect(drawnName("old mailbox", "old-mail")).toBe("[old mail]box");
    expect(drawnName("housewarden.md", "warden")).toBe("house[warden].md");
    expect(drawnName("warden-housewarden", "warden")).toBe("[warden]-housewarden");
    expect(drawnName("说明-山水.md", "山水")).toBe("说明-[山水].md");
    expect(drawnName("the-foo-bar.md", "foob")).toBe("the-[foo-b]ar.md");
    expect(drawnName("foo-bar-notes.md", "notes foobar")).toBe("[foo-bar]-[notes].md");
    expect(drawnName("step2-notes.md", "step 2")).toBe("[step2]-notes.md");
  });

  it("marks each word by itself where they stand apart, and those of a path", () => {
    expect(drawnName("check that it is a page", "page check")).toBe("[check] that it is a [page]");
    expect(drawnName("index.html", "pictures/index.html")).toBe("[index.html]");
    expect(drawnName("open", "en")).toBe("open");
    expect(drawnName("a-b", "- /")).toBe("a-b");
  });

  it("tells a name that has it all from one whose place has the rest", () => {
    expect(isPlaced("handoff.md", "lark-lead handoff")).toBe(true);
    expect(isPlaced("lark-lead-handoff.md", "handoff lark-lead")).toBe(false);
  });
});

describe("marked", () => {
  it("marks only the run where the words stand together as they were typed", () => {
    expect(drawn("It failed to connect to  the bus, to the end", "connect to the bus")).toBe(
      "It failed to [connect to  the bus], to the end",
    );
    expect(drawn("the bus will connect", "connect the")).toBe("[the] bus will [connect]");
  });

  it("takes words in quotes as they stand, to the end of the last, and a lone quote as a letter", () => {
    expect(drawn("we need stopgap; need stopgaps", '"need stopgap"')).toBe(
      "we [need stopgap]; need stopgaps",
    );
    expect(drawn("we need stopgap", "“need stopgap” we")).toBe("[we] [need stopgap]");
    expect(drawn('5" wide', '5"')).toBe('[5"] wide');
  });

  it("marks each word at a word's start, in capitals or not, as the daemon finds it", () => {
    expect(drawn("Reload it: a button to reload.", "reload BUTTON")).toBe(
      "[Reload] it: a [button] to [reload].",
    );
    expect(drawn("Search the SearchField, not the research", "search")).toBe(
      "[Search] the [Search]Field, not the research",
    );
    expect(drawn("把重新加载按钮", "按钮")).toBe("把重新加载[按钮]");
  });

  it("marks the longer of two words that start alike", () => {
    expect(drawn("a buttonhole", "button buttonhole")).toBe("a [buttonhole]");
  });

  it("takes a word for its characters, whatever they mean to a pattern", () => {
    expect(drawn("(x) a.b aXb", "a.b (x)")).toBe("[(x)] [a.b] aXb");
  });

  it("marks nothing where nothing was asked for", () => {
    expect(marked("a", " ")).toEqual([{ text: "a", isFound: false }]);
  });
});
