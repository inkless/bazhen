import { expect, it } from "vitest";
import { grammarLicences, isAllowed } from "./page-licences.ts";

const LIST = ["MIT", "Apache-2.0"];

it("allows a licence on the list, or a choice that has one on it", () => {
  const named = [
    "MIT",
    "apache-2.0",
    "(MIT OR GPL-3.0)",
    "GPL-3.0 OR Apache-2.0",
    "MIT AND Apache-2.0",
  ];
  expect(named.filter((name) => !isAllowed(name, LIST))).toEqual([]);
});

it("refuses a licence that isn't on the list, and one it can't read", () => {
  const named = [
    "GPL-3.0",
    "MIT AND GPL-3.0",
    "MIT OR (GPL-3.0 AND MIT)",
    "SEE LICENSE IN x",
    "MITx",
    "",
    undefined,
    { type: "MIT" },
  ];
  expect(named.filter((name) => isAllowed(name, LIST))).toEqual([]);
});

const RULE = `${"=".repeat(105)}\n`;
const part = (files: string, licence: string, text: string) =>
  `Files:   ${files}\nLicense: https://example.org/${text}\nSPDX:    ${licence}\n---\n${text}`;
const GRAMMARS = {
  notice: [
    "What this is.\n\n",
    `${part("a.json, a-b.json", "MIT", "of a")}\n\n`,
    `${part("b.json", "MPL-2.0", "of b")}\n\n`,
    `${part("c.json", "MPL-2.0", "of c")}\n\n`,
  ].join(RULE),
  sources: new Map(["a", "b", "c", "d", "e"].map((name) => [name, `https://example.org/${name}`])),
  excepted: { b: "MPL-2.0", c: "GPL-3.0" },
  kept: {
    d: { source: "https://example.org/d", file: "licences/yaml.tmbundle/YAML-license.txt" },
    e: { source: "https://example.org/e-before", file: "licences/yaml.tmbundle/YAML-license.txt" },
  },
};

const said = (...names: string[]) => {
  try {
    return grammarLicences(names, GRAMMARS, LIST);
  } catch (error) {
    return [String(error)];
  }
};

it("gives the licence of each grammar in the page, a shared one once, in its maker's words", () => {
  expect(said("a-b", "a", "b", "d")).toEqual([
    part("a.json, a-b.json", "MIT", "of a"),
    `The grammar b, whose source is at https://example.org/b\n\n${part("b.json", "MPL-2.0", "of b")}`,
    expect.stringMatching(
      /^The grammar d, from https:\/\/example\.org\/d\n\nThe MIT License \(MIT\)\n\nCopyright \(c\) 2015 Fichte/,
    ),
  ]);
});

it("stops at a grammar with no known licence, another than it was let through for, or a new source", () => {
  expect(said("json")).toEqual([expect.stringContaining("json, from undefined, has no licence")]);
  expect(said("c")).toEqual([expect.stringContaining("The grammar c is under MPL-2.0, which")]);
  expect(said("e")).toEqual([expect.stringContaining("e, from https://example.org/e, has no")]);
});
