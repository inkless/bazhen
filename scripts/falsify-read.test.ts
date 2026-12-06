import { describe, expect, it } from "vitest";
import {
  changesCode,
  failsTest,
  fileRefs,
  manifestNames,
  newTests,
  titlesEachCase,
  workspaceExports,
} from "./falsify-read.ts";
import type { TestCall } from "./test-calls.ts";

const lines = (...text: string[]) => `${text.join("\n")}\n`;
const tests = (...titles: string[]) => lines(...titles.map((t) => `it("${t}", () => {});`));
const each = (title: string) => `it.each(rows)("${title}", () => {});`;
const titled = (body: string[] | string): TestCall => ({
  title: "t %s",
  titleTokens: "[]",
  body: typeof body === "string" ? body : JSON.stringify(body),
});

describe("newTests", () => {
  it("counts a title new only when HEAD has more of it than the base", () => {
    const head = tests("b", "c", "a", "b", "b", "c");
    expect(newTests(tests("a", "b", "b"), head)).toEqual({ titles: ["c", "b"], formatted: [] });
    expect(newTests(undefined, head)).toEqual({ titles: ["b", "c", "a"], formatted: [] });
  });

  it("counts a title it can't read by its tokens, and names the new ones once as null", () => {
    const base = lines("it(name, () => {});", "it(gone, () => {});", "it(left, () => {});");
    const head = lines("it(name, () => {});", "it(other, () => {});", "it(more, () => {});");
    expect(newTests(base, head)).toEqual({ titles: [null], formatted: [] });
  });

  it("marks a new title formatted when a new call of it titles each case", () => {
    const found = newTests(
      lines(each("old %s")),
      lines(each("old %s"), each("new %s"), 'it("plain", () => {});'),
    );
    expect(found).toEqual({ titles: ["new %s", "plain"], formatted: ["new %s"] });
  });

  it("reads two titles differing only in a lone surrogate alike", () => {
    expect(newTests(tests("\\ud800x"), tests("\\udc00x"))).toEqual({ titles: [], formatted: [] });
  });

  it("says which side it can't read, and why", () => {
    const why = "an unterminated literal at offset 3";
    expect(newTests("it(`a", tests("a"))).toBe(`the base's copy has ${why}`);
    expect(newTests(tests("a"), "it(`a")).toBe(`HEAD's copy has ${why}`);
  });
});

describe("titlesEachCase", () => {
  it("tells a call whose chain titles each case from one whose title is its own", () => {
    const calls = [
      titled(["it", ".", "each", "(", "rows", ")", "(", "\0", ")"]),
      titled(["test", ".", "concurrent", ".", "for", "(", "rows", ")", "(", "\0", ")"]),
      titled(["it", ".", "each", "`a`", "(", "\0", ")"]),
      titled(["it", "(", "\0", ",", "(", ")", "=>", "x", ".", "each", ")"]),
      titled(["it", ".", "runIf", "(", "x", ".", "for", ")", "(", "\0", ")"]),
      titled(["it", "(", "\0", ")"]),
      titled("it.each(rows)"),
    ];
    expect(calls.map(titlesEachCase)).toEqual([true, true, true, false, false, false, false]);
  });
});

describe("failsTest", () => {
  it("tells a test written with .fails from one that isn't", () => {
    const source = lines(
      'it.fails("inverted", () => {});',
      'test.concurrent.fails("too", () => {});',
      'it("plain", () => {});',
    );
    expect(["inverted", "too", "plain", "absent"].map((t) => failsTest(source, t))).toEqual([
      true,
      true,
      false,
      false,
    ]);
    expect(failsTest("it.fails(`a", "a")).toBe(false);
  });
});

describe("changesCode", () => {
  it("compares code by its tokens, or unreadable text without its whitespace", () => {
    const pairs: [string, string][] = [
      ["export const v = 2;\n", "export const v = 2; // BROKEN\n"],
      ["export const v = 2;\n", "export const v = 3;\n"],
      ['"a', '"a '],
      ['"a', '"b'],
      ["const v = 2;", "const v = 2;\n// one more token? no: a comment"],
      ["const v = 2;", "const v = 2; v;"],
    ];
    expect(pairs.map(([before, after]) => changesCode(before, after))).toEqual([
      false,
      true,
      false,
      true,
      false,
      true,
    ]);
  });
});

// The repository's target/, spelt so this file's own source names no binary in it.
const TARGET = ["tar", "get"].join("");
const named = (path: string, ...source: string[]) => fileRefs(path, source.join("\n")).binaries;
const opens = (source: string) => fileRefs("scripts/x.ts", source).opensStandards;

describe("fileRefs", () => {
  const TEST = "packages/core/src/terminal.test.ts";
  const imports = (source: string) => fileRefs(TEST, source).imports;

  it("reads each runtime import, a relative one as the paths node may take it for", () => {
    expect(imports('import { a } from "./terminal.ts";\nimport { b } from "../lib/y.ts";')).toEqual(
      [{ relative: ["packages/core/src/terminal.ts"] }, { relative: ["packages/core/lib/y.ts"] }],
    );
    expect(imports('import { a } from "./util";')).toEqual([
      {
        relative: [
          "packages/core/src/util",
          "packages/core/src/util.ts",
          "packages/core/src/util.tsx",
          "packages/core/src/util/index.ts",
        ],
      },
    ]);
    expect(
      imports(
        'import { s } from "@bazhen/protocol/messages";\nimport "vitest";\nexport * from "@bazhen/";',
      ),
    ).toEqual([
      { bare: "@bazhen/protocol/messages", workspace: "@bazhen/protocol" },
      { bare: "@bazhen/", workspace: null },
      { bare: "vitest", workspace: null },
    ]);
    expect(
      imports('const m = await import("../../protocol/src/x.ts");\nimport "./setup.ts";'),
    ).toEqual([
      { relative: ["packages/protocol/src/x.ts"] },
      { relative: ["packages/core/src/setup.ts"] },
    ]);
    expect(imports('import type { T } from "@bazhen/protocol";')).toEqual([]);
  });

  it("reads a path joined to the repository and a URL resolving into its target as a binary", () => {
    expect(
      named(
        "apps/daemon/src/terminals/x.ts",
        `const CLI = join(repo, "${TARGET}/release/bazhen");`,
        `const H = new URL('../../../../${TARGET}/release-holder/bazhen-holder', import.meta.url);`,
        `const R = \`${TARGET}/debug/bazhen-holder-replay\`;`,
        `const again = "${TARGET}/release/bazhen";`,
      ),
    ).toEqual(["release/bazhen", "debug/bazhen-holder-replay", "release-holder/bazhen-holder"]);
    expect(
      named(
        "tests/cli/x.test.ts",
        `hookClient: { path: "/repo/${TARGET}/release/bazhen-hook" },`,
        `new URL("../${TARGET}/release/bazhen", import.meta.url);`,
        `const built = "${TARGET}/falsify/release/bazhen";`,
      ),
    ).toEqual([]);
  });

  it("reads the files a test runs, the sources it names from the root, and what it opens", () => {
    const found = fileRefs(
      "scripts/falsify.medium.test.ts",
      [
        'const SCRIPT = fileURLToPath(new URL("falsify.ts", import.meta.url));',
        'const MAIN = join(repo, "apps/d/src/main.ts");',
        'const MAKEFILE = join(repo, "Makefile");',
      ].join("\n"),
    );
    expect(found).toMatchObject({
      urls: ["scripts/falsify.ts"],
      rootSources: ["apps/d/src/main.ts"],
      namesMakefile: true,
      opensStandards: false,
    });
    expect(
      [
        "const path = new URL(`../standards/${file}`, import.meta.url);",
        'const config = new URL("../standards.json", import.meta.url);',
      ].map(opens),
    ).toEqual([true, false]);
    expect(fileRefs(TEST, 'const README = join(repo, "README.md");').namesMakefile).toBe(false);
  });
});

describe("manifestNames", () => {
  it("gives a manifest's package and binary names and no dependency's", () => {
    const manifest = [
      "[package]",
      'name = "bazhen-holder-engine"',
      "[dependencies]",
      'vt = { package = "alacritty", version = "1" }',
      "[[bin]]",
      'name = "bazhen-holder-replay"',
      'path = "src/bin/replay.rs"',
    ].join("\n");
    expect(manifestNames(manifest)).toEqual(["bazhen-holder-engine", "bazhen-holder-replay"]);
  });
});

describe("workspaceExports", () => {
  it("maps each package specifier its exports name to the file, and refuses what isn't JSON", () => {
    const protocol = JSON.stringify({
      name: "@bazhen/protocol",
      exports: { ".": "./src/index.ts", "./id": "./src/id.ts", "./x": { import: "./x.ts" } },
    });
    expect(
      workspaceExports([
        ["packages/protocol", protocol],
        ["apps/web", '{"name":"@bazhen/web"}'],
        ["apps/list", '{"name":"@bazhen/list","exports":["./a.ts"]}'],
      ]),
    ).toEqual({
      "@bazhen/protocol": "packages/protocol/src/index.ts",
      "@bazhen/protocol/id": "packages/protocol/src/id.ts",
    });
    expect(workspaceExports([["apps/bad", "{"]])).toMatch(/^apps\/bad\/package\.json isn't JSON: /);
  });
});
