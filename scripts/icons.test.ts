import { describe, expect, it } from "vitest";
import { listDrift, parseIcon, readPin, readmeIcons, renderModule } from "./icons.ts";

const ROOT = [
  'xmlns="http://www.w3.org/2000/svg"',
  'width="24"',
  'height="24"',
  'viewBox="0 0 24 24"',
  'fill="none"',
  'stroke="currentColor"',
  'stroke-width="2"',
  'stroke-linecap="round"',
  'stroke-linejoin="round"',
];
const svg = (body: string, root = ROOT) =>
  `<!-- @license lucide-static v1.0.0 - ISC -->\n<svg\n  class="lucide lucide-x"\n  ${root.join("\n  ")}\n>\n  ${body}\n</svg>\n`;
const without = (attribute: string) => ROOT.filter((a) => !a.startsWith(`${attribute}=`));
const swapped = (attribute: string, value: string) =>
  ROOT.map((a) => (a.startsWith(`${attribute}=`) ? `${attribute}="${value}"` : a));

describe("parseIcon", () => {
  it("reads a rect and a path as the shapes they are, in order", () => {
    const shapes = parseIcon(
      "x",
      svg('<rect width="18" height="18" x="3" y="3" rx="2" />\n  <path d="m7 11 2-2-2-2" />'),
    );
    expect(shapes).toEqual([
      {
        tag: "rect",
        attrs: [
          ["width", "18"],
          ["height", "18"],
          ["x", "3"],
          ["y", "3"],
          ["rx", "2"],
        ],
      },
      { tag: "path", attrs: [["d", "m7 11 2-2-2-2"]] },
    ]);
  });

  it.each([
    ["a script", svg('<script src="x" />')],
    ["a style", svg('<style d="a" />')],
    ["an event handler", svg('<path d="M0 0" onload="run()" />')],
    ["a link", svg('<path d="M0 0" href="https://x" />')],
    ["a value that closes the JSX string", svg('<path d="M0 0&quot;{x}" />')],
    ["a path with an expression", svg('<path d="{evil}" />')],
    ["a shape that isn't self-closed", svg('<path d="M0 0"></path>')],
    ["text beside the shapes", svg('hello <path d="M0 0" />')],
    ["no shapes", svg("")],
  ])("refuses %s", (_what, source) => {
    expect(() => parseIcon("x", source)).toThrow("design/icons/x.svg");
  });

  it.each([
    ["another view box", swapped("viewBox", "0 0 16 16")],
    ["a stroke that isn't the text's colour", swapped("stroke", "red")],
    ["another stroke width", swapped("stroke-width", "1")],
    ["no fill", without("fill")],
  ])("refuses an svg with %s", (_what, root) => {
    expect(() => parseIcon("x", svg('<path d="M0 0" />', root))).toThrow("svg");
  });

  it("refuses a tag named for what every object has", () => {
    expect(() => parseIcon("x", svg("<constructor />"))).toThrow("isn't a shape Icon draws");
    expect(() => parseIcon("x", svg('<toString d="M0 0" />'))).toThrow("isn't a shape Icon draws");
  });

  it("refuses a comment that splits a tag, and any comment but Lucide's licence line", () => {
    const refusal = "a comment other than Lucide's licence line";
    expect(() => parseIcon("x", svg('<pa<!-- -->th d="M0 0" />'))).toThrow(refusal);
    expect(() => parseIcon("x", svg('<!-- hi --><path d="M0 0" />'))).toThrow(refusal);
  });

  describe("a licence line that isn't Lucide's whole line", () => {
    const refusal = "a comment other than Lucide's licence line";
    const body = svg('<path d="M0 0" />').replace(/^.*\n/, "");

    it("is refused when an HTML parser ends the comment early at --!>", () => {
      const evil = "<!-- @license lucide-static v1.0.0 --!><img src=x onerror=alert(1)><!-- -->\n";
      expect(() => parseIcon("x", evil + body)).toThrow(refusal);
    });

    it("is refused when a script sits inside the comment", () => {
      const evil = "<!-- @license lucide-static v1.0.0 - ISC <script>x()</script> -->\n";
      expect(() => parseIcon("x", evil + body)).toThrow(refusal);
    });

    it("is refused when the version isn't x.y.z", () => {
      const evil = "<!-- @license lucide-static v1 - ISC -->\n";
      expect(() => parseIcon("x", evil + body)).toThrow(refusal);
    });
  });

  it("refuses an svg attribute named for what every object has", () => {
    expect(() => parseIcon("x", svg('<path d="M0 0" />', [...ROOT, 'constructor="x"']))).toThrow(
      "svg has constructor",
    );
  });

  it("refuses a name that would be written into the generated code", () => {
    expect(() => parseIcon('x": (alert(1), <></>), "y', svg('<path d="M0 0" />'))).toThrow(
      "a-z, 0-9 and hyphens",
    );
  });

  it("refuses an svg attribute outside the root set and class", () => {
    expect(() => parseIcon("x", svg('<path d="M0 0" />', [...ROOT, 'onclick="x"']))).toThrow(
      "svg has onclick",
    );
  });
});

describe("renderModule", () => {
  it("escapes a name written as a key, and points at the licence", () => {
    const module = renderModule({ 'a"b': [{ tag: "path", attrs: [["d", "M1 1"]] }] });
    expect(module).toContain('"a\\"b": (');
    expect(module).toContain("design/icons/LICENSE");
  });

  it("writes each icon under its name, sorted, and the type of the names", () => {
    const module = renderModule({
      b: [{ tag: "path", attrs: [["d", "M1 1"]] }],
      a: [
        {
          tag: "circle",
          attrs: [
            ["cx", "1"],
            ["cy", "2"],
            ["r", "3"],
          ],
        },
      ],
    });
    expect(module).toContain('"a": (');
    expect(module.indexOf('"a"')).toBeLessThan(module.indexOf('"b"'));
    expect(module).toContain('<circle cx="1" cy="2" r="3" />');
    expect(module).toContain("export type IconName = keyof typeof ICONS;");
  });
});

describe("readmeIcons and listDrift", () => {
  const readme =
    "# Icons\n\nRun `make icons`.\n\n## Icons\n\n- Marks: `check`, `x`,\n  `trash-2`.\n\n## Adding\n\nCopy `foo`.\n";

  it("reads only the names under the Icons heading", () => {
    expect(readmeIcons(readme)).toEqual(["check", "x", "trash-2"]);
  });

  it("names the files the list lacks and the listed names with no file", () => {
    expect(listDrift(["check", "x"], ["check", "plus", "menu"])).toEqual({
      missing: ["menu", "plus"],
      extra: ["x"],
    });
  });

  it("is empty when the list and the files agree", () => {
    expect(listDrift(["a", "b"], ["b", "a"])).toEqual({ missing: [], extra: [] });
  });
});

const integrity = `sha512-${"A".repeat(86)}==`;
const pin = (fields: object) => JSON.stringify({ package: "lucide-static", ...fields });

describe("readPin", () => {
  it("reads a version and an integrity", () => {
    expect(readPin(pin({ version: "1.91.0", integrity }))).toEqual({
      package: "lucide-static",
      version: "1.91.0",
      integrity,
    });
  });

  it("refuses a package that isn't lucide-static", () => {
    expect(readPin(JSON.stringify({ package: "lucide", version: "1.0.0", integrity }))).toBe(
      "lucide.json's package isn't lucide-static",
    );
  });

  it("refuses a version that isn't x.y.z", () => {
    expect(typeof readPin(pin({ version: "latest", integrity }))).toBe("string");
  });

  it("refuses an integrity that isn't sha512", () => {
    expect(typeof readPin(pin({ version: "1.0.0", integrity: "sha1-abc" }))).toBe("string");
  });

  it("refuses a pin with no integrity", () => {
    expect(typeof readPin(pin({ version: "1.0.0" }))).toBe("string");
  });

  it("refuses JSON that isn't", () => {
    expect(typeof readPin("{")).toBe("string");
  });
});
