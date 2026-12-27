import { describe, expect, it } from "vitest";
import { marked } from "./marks.ts";

/** `text` with what is marked for `find` in brackets. */
const drawn = (text: string, find: string) =>
  marked(text, find)
    .map((part) => (part.isFound ? `[${part.text}]` : part.text))
    .join("");

describe("marked", () => {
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
    expect(drawn("a.b (x) aXb", "a.b (x)")).toBe("[a.b] [(x)] aXb");
  });

  it("marks nothing where nothing was asked for", () => {
    expect(marked("a", " ")).toEqual([{ text: "a", isFound: false }]);
  });
});
