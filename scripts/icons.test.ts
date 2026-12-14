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

  it("refuses an svg attribute outside the root set and class", () => {
    expect(() => parseIcon("x", svg('<path d="M0 0" />', [...ROOT, 'onclick="x"']))).toThrow(
      "svg has onclick",
    );
  });
});

describe("renderModule", () => {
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

  it.each([
    ["a version that isn't x.y.z", pin({ version: "latest", integrity })],
    ["an integrity that isn't sha512", pin({ version: "1.0.0", integrity: "sha1-abc" })],
    ["no integrity", pin({ version: "1.0.0" })],
    ["JSON that isn't", "{"],
  ])("refuses %s", (_what, text) => {
    expect(typeof readPin(text)).toBe("string");
  });
});
