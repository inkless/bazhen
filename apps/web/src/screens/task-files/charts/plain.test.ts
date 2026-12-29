import { render } from "mermaid";
import { describe, expect, it } from "vitest";
import { isPlain } from "./plain.ts";

const svg = (inside: string, more = "") =>
  `<svg xmlns="http://www.w3.org/2000/svg"${more}>${inside}</svg>`;

/** A chart of each kind that agents write most, and what is odd in what a chart may ask for. */
const CHARTS = [
  "flowchart LR\n A[Start] --> B{Ok?}\n B -->|yes & no| C[(Store)]\n style A fill:#f9f,stroke:#333",
  "flowchart TD\n subgraph one\n a-.->b\n end\n classDef x fill:#c81414,opacity:0.5\n class a x",
  "sequenceDiagram\n A->>B: Hi\n loop Each day\n B-->>A: Ho\n end\n Note over A,B: Words",
  "stateDiagram-v2\n [*] --> Idle\n Idle --> [*]",
  "classDiagram\n Animal <|-- Duck\n Animal : +int age",
  "erDiagram\n AGENT ||--o{ TASK : has",
  "gantt\n dateFormat YYYY-MM-DD\n section A\n One :a, 2026-01-01, 3d\n Two :crit, after a, 2d",
  'pie title Pets\n "Dogs" : 3\n "Cats" : 5',
  "mindmap\n root((Bazhen))\n  One\n  Two",
  "timeline\n title Days\n 2025 : One\n 2026 : Two",
  "gitGraph\n commit\n branch b\n commit\n checkout main\n merge b",
  "sankey-beta\n a,b,3\n a,c,5",
  'flowchart LR\n A-->B\n click A "https://e.example" "Open"',
  'pie\n "a\tb" : 1',
  "mindmap\n root((a\tb))\n  c",
];

describe("the check on a chart's picture", () => {
  it.each(CHARTS)("passes what mermaid draws: %s", async (text) => {
    const drawn = await render("c", text, {
      config: { theme: "base", securityLevel: "stricter", output: { cssVariables: false } },
    } as Parameters<typeof render>[2]);
    expect(isPlain(drawn.svg)).toBe(true);
  });

  it.each([
    ["a script", "<script>1</script>"],
    ["a script by a prefix", "<s:script/>"],
    ["HTML", "<foreignObject/>"],
    ["a picture", '<image href="x"/>'],
    ["another part drawn again", '<use href="#a"/>'],
    ["a stylesheet", "<style>a{}</style>"],
    ["a link", '<a href="x"/>'],
    ["what moves", "<animate/>"],
    ["a filter", "<filter/>"],
    ["a filter as an attribute", '<rect filter="blur(90px)"/>'],
    ["a filter as a style", '<rect style="filter:blur(90px)"/>'],
    [
      "a filter after a style it may have",
      '<rect style="mix-blend-mode:multiply;filter:blur(9px)"/>',
    ],
    ["a style with an escape", '<rect style="\\66ilter:blur(90px)"/>'],
    ["a style with a reference", '<rect style="&#102;ilter:blur(90px)"/>'],
    ["a handler", '<rect onclick="x"/>'],
    ["an address of elsewhere", '<rect fill="url(https://e.example)"/>'],
    ["an address behind another colour", '<rect fill="rgb(1,1,1) url(//e.example)"/>'],
    ["a colour with an escape", '<rect fill="\\72 ed"/>'],
    ["a colour with a reference", '<rect fill="&amp;red"/>'],
    ["another cursor", '<rect cursor="wait"/>'],
    ["a pattern", "<pattern/>"],
    ["a mask", "<mask/>"],
    ["a comment", "<!-- -->"],
    ["characters read as they are", "<![CDATA[x]]>"],
    ["an instruction", "<?x?>"],
    ["a doctype", "<!DOCTYPE x>"],
    ["a value in other quotes", "<rect x='1'/>"],
    ["a value with none", "<rect x=1/>"],
    ["millions of dashes", '<path stroke-dasharray="4 0.001"/>'],
    ["millions of dashes behind a tab", '<path stroke-dasharray="1&#9;0.001"/>'],
    ["dashes in a unit", '<path stroke-dasharray="1em"/>'],
    ["a part made smaller, dashes and all", '<g transform="scale(0.002)"/>'],
    ["a part made smaller by another name", '<g transform="translate(1) matrix(1 0 0 1 0 0)"/>'],
    ["a picture within the picture", "<svg/>"],
    ["accents without end on a letter", `<text>a${"\u0301".repeat(40)}</text>`],
    ["characters joined without end", `<text>${"\u{1f468}\u200d".repeat(40)}</text>`],
    ["more parts than any chart", "<g/>".repeat(10_001)],
    ["more dashed parts than any chart", '<path stroke-dasharray="3"/>'.repeat(1_001)],
    ["more shaded parts than any chart", '<path fill="url(#a)"/>'.repeat(501)],
    ["another language's part", '<g xmlns="http://www.w3.org/1999/xhtml"/>'],
  ])("refuses %s", (_, inside) => {
    expect([isPlain(svg("<g/>")), isPlain(svg(inside))]).toEqual([true, false]);
  });

  it.each([
    ["words of many accents", `<text>${"Zürich, Việt Nam e\u0323\u0302 ".repeat(400)}</text>`],
    ["a word without end", `<text>${"w".repeat(9_000)}</text>`],
    ["a family, joined", "<text>\u{1f468}\u200d\u{1f469}\u200d\u{1f467}\u200d\u{1f466}</text>"],
    ["a part moved and turned", '<g transform="translate(5, 6) rotate(-45)"/>'],
    ["dashes of two lengths", '<path stroke-dasharray="5, 0.5"/>'],
    ["no dashes", '<path stroke-dasharray="none"/>'.repeat(1_001)],
  ])("passes %s", (_, inside) => {
    expect(isPlain(svg(inside))).toBe(true);
  });

  it.each([
    ["a tag that is never closed", "<g>"],
    ["a picture within it that is never closed", '<svg xmlns="http://www.w3.org/2000/svg">'],
    ["one closed twice", "<g></g></g>"],
    ["two closed crosswise", "<g><text></g></text>"],
    ["a second picture after the first", '</svg><svg xmlns="http://www.w3.org/2000/svg">'],
    ["a closing tag with a value", '<g></g class="a">'],
    ["an attribute twice", '<g class="a" class="b"/>'],
    ["a reference to nothing", "<text>&nope;</text>"],
    ["a control character", "<text>\0</text>"],
    ["what is no character", "<text>\uffff</text>"],
    ["another space between two attributes", '<g class="a"\u00a0id="b"/>'],
    ["half a character", "<text>\ud83d</text>"],
    ["the end of what isn't begun", "<text>]]></text>"],
  ])("refuses what isn't well formed, as no browser would show it: %s", (_, inside) => {
    expect(isPlain(svg(inside))).toBe(false);
  });

  it("refuses a picture with anything before, after or around it", () => {
    const whole = svg("<g/>");
    expect([`\n${whole}`, `${whole}\n`, `<html>${whole}</html>`, "", "<svg "].map(isPlain)).toEqual(
      [false, false, false, false, false],
    );
  });

  it("takes a chart's own colours, dashes and words with any character", () => {
    const inside =
      '<path fill="url(#c-g-1)" stroke="rgb(1, 2, 3)" stroke-dasharray="3, 3"/>' +
      '<text data-ast="e:A&gt;B">a > b &amp; "c"</text>';
    expect(isPlain(svg(inside, ' style="max-width:886.5px"'))).toBe(true);
  });
});
