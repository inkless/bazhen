// @vitest-environment happy-dom
import { describe, expect, it } from "vitest";
import { MOST_CELLS, MOST_DRAWN, readMarkdown, withCharacters } from "./page.ts";

const headingsOf = (text: string) => [...(readMarkdown(text)?.headings.values() ?? [])];

describe("a page of Markdown", () => {
  it("has each heading of its own with its level and words, told apart where they are alike", () => {
    const headings = headingsOf(
      "# A *b* `c` &amp; d\n\n## Same!\n\n## Same\n\n> # Quoted\n\n### Zoë_1-2\n",
    );
    expect(headings).toEqual([
      { text: "A b c & d", depth: 1, slug: "a-b-c--d" },
      { text: "Same!", depth: 2, slug: "same" },
      { text: "Same", depth: 2, slug: "same-1" },
      { text: "Zoë_1-2", depth: 3, slug: "zoë_1-2" },
    ]);
  });

  it("has a slug for each heading, even where one is written as another's would be", () => {
    const slugs = headingsOf("# Same\n\n# Same\n\n# Same-1\n\n# Same\n").map(({ slug }) => slug);
    expect(slugs).toEqual(["same", "same-1", "same-1-1", "same-2"]);
  });

  it.each(["", "> ", "  "])(
    "isn't drawn when its tables have too many cells, after %j",
    (before) => {
      const table = (rows: number) =>
        [`|${"a|".repeat(99)}`, `|${"-|".repeat(99)}`, ...Array.from({ length: rows }, () => "|")]
          .map((line) => before + line)
          .join("\n");
      expect(readMarkdown(table(MOST_CELLS / 100 - 20))).toBeDefined();
      expect(readMarkdown(table(MOST_CELLS / 100))).toBeUndefined();
      const half = table(MOST_CELLS / 200);
      expect(readMarkdown(`${half}\n\n${half}`)).toBeUndefined();
    },
  );

  it("isn't drawn when it is too long, or nested too deep to be read", () => {
    expect(readMarkdown("a".repeat(MOST_DRAWN))).toBeDefined();
    expect(readMarkdown("a".repeat(MOST_DRAWN + 1))).toBeUndefined();
    expect(readMarkdown(">".repeat(20_000))).toBeUndefined();
  });
});

describe("a character reference", () => {
  it("is read as its character, and what isn't one stays as it is written", () => {
    expect(withCharacters("a &lt;b&gt; &#65;&#x42; &copy; &nosuch; & &amp;lt;")).toBe(
      "a <b> AB © &nosuch; & &lt;",
    );
  });
});

describe("a page of charts", () => {
  it.each([
    ["```mermaid\npie\n```", 1],
    ["~~~Mermaid theme\npie\n~~~", 1],
    ["- a\n\n  ```mermaid\n  pie\n  ```", 1],
    ["```mermaid\n\n```", 0],
    ["```mermaidjs\npie\n```", 0],
    ["```\nmermaid\n```", 0],
    ["```mermaid\npie \uE000name\uE001\n```", 0],
  ])("has a block named mermaid drawn as a chart, and no other: %j", (text, count) => {
    expect(readMarkdown(text)?.charts.size).toBe(count);
  });
});
