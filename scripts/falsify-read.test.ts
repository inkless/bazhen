import { describe, expect, it } from "vitest";
import { parseCorpus } from "./standards-corpus-cases.ts";
import {
  changesCode,
  corpusCases,
  type FileSides,
  movedRefusal,
  failsTest,
  fileRefs,
  framePath,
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
  lines: [1, 1],
});

describe("newTests", () => {
  it("counts a title new only when HEAD has more of it than the base", () => {
    const head = tests("b", "c", "a", "b", "b", "c");
    expect(newTests(tests("a", "b", "b"), head)).toMatchObject({ titles: ["c", "b"] });
    expect(newTests(undefined, head)).toMatchObject({ titles: ["b", "c", "a"] });
  });

  it("counts a title it can't read by its tokens, and names the new ones once as null", () => {
    const base = lines("it(name, () => {});", "it(gone, () => {});", "it(left, () => {});");
    const head = lines("it(name, () => {});", "it(other, () => {});", "it(more, () => {});");
    expect(newTests(base, head)).toEqual({ titles: [null], formatted: [], lines: [] });
  });

  it("marks a new title formatted when a new call of it titles each case", () => {
    const found = newTests(
      lines(each("old %s")),
      lines(each("old %s"), each("new %s"), 'it("plain", () => {});'),
    );
    expect(found).toMatchObject({ titles: ["new %s", "plain"], formatted: ["new %s"] });
  });

  it("gives each new title the lines of every call at HEAD that has it", () => {
    const head = lines(
      'it("kept", () => {});',
      'it("twice", () => {});',
      "it.each([",
      "  1,",
      '])("new %s", () => {});',
      'it("twice", () => {});',
    );
    expect(newTests(tests("kept", "twice"), head)).toEqual({
      titles: ["new %s", "twice"],
      formatted: ["new %s"],
      lines: [
        ["new %s", [[3, 5]]],
        [
          "twice",
          [
            [2, 2],
            [6, 6],
          ],
        ],
      ],
    });
  });

  it("reads two titles differing only in a lone surrogate alike", () => {
    expect(newTests(tests("\\ud800x"), tests("\\udc00x"))).toEqual({
      titles: [],
      formatted: [],
      lines: [],
    });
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

const MACROS = `
[rules]
"macros.defines-macro" = "^x"

[base.files]
"a.rs" = "base"

[[case]]
name = "flags a macro"
from = "scripts/x.test.ts › flags"
files = { "b.rs" = "macro_rules!" }
drop = ["a.rs"]
[case.args]
macroModules = { "crates/a/src/lib.rs" = "read" }
[[case.finding]]
rule = "macros.defines-macro"
file = "b.rs"
line = 1
text = "b.rs:1: defines a macro"

[[case]]
name = "edits the base"
edit = [{ file = "a.rs", old = "ba", new = "ca" }]
`;
const MACROS_FILE = "standards/corpus/macros.toml";

/** The names of the cases `corpusCases` found, or the side it couldn't read. */
const caseNames = (found: ReturnType<typeof corpusCases>) =>
  Array.isArray(found) ? found.map((c) => c.name) : found.side;

/** The first case of the corpus `MACROS`, which moved out of `scripts/x.test.ts › flags`. */
function movedCase() {
  const [moved] = parseCorpus({ [MACROS_FILE]: MACROS });
  if (moved === undefined) throw new Error("MACROS has no case");
  return moved;
}

/** `scripts/x.test.ts` as the branch changed it: the test `flags` gone, its body `flags`. */
const olds = (flags: string, other = "{}"): Record<string, FileSides> => ({
  "scripts/x.test.ts": {
    file: "scripts/x.test.ts",
    base: lines(`it("flags", () => ${flags});`, `it("other", () => ${other});`),
    head: lines('it("other", () => {});'),
    counterpart: null,
  },
});

/** Whether a case moved out of `flags`, whose input is `path`, is tied to it by `literal`. */
const tiedBy = (literal: string, path: string) =>
  movedRefusal(
    { from: "scripts/x.test.ts › flags", files: { [path]: "" }, findings: [], args: {} },
    olds(`check(${literal})`),
  ) === undefined;

describe("corpusCases", () => {
  it("takes a case as new only when what it checks changed, and says which side can't be read", () => {
    const base = { [MACROS_FILE]: MACROS };
    const names = (head: string) => caseNames(corpusCases(base, { [MACROS_FILE]: head }, {}));
    const moved = MACROS.replace(
      'name = "flags a macro"',
      'name = "flags a macro"\nuses = ["x"]',
    ).replace('from = "scripts/x.test.ts › flags"\n', "");
    expect([
      names(moved),
      names(MACROS.replace('"^x"', '"^y"')),
      names(MACROS.replace("edits the base", "edits it")),
      names(MACROS.replace("line = 1", "line = 1.0")),
      names("x ="),
    ]).toEqual([[], ["flags a macro"], ["edits it"], [], "head"]);
    expect(corpusCases({ x: "" }, base, {})).toMatchObject({ side: "base" });
  });

  it("takes no case as new for a change to the base it leaves as it was", () => {
    const names = (head: string) =>
      caseNames(corpusCases({ [MACROS_FILE]: MACROS }, { [MACROS_FILE]: head }, {}));
    expect([
      names(MACROS.replace('"a.rs" = "base"', '"a.rs" = "base"\n"c.rs" = ""')),
      names(MACROS.replace('"a.rs" = "base"', '"a.rs" = "bake"')),
    ]).toEqual([[], ["edits the base"]]);
  });

  it("takes a case as new when a base file one of its findings names changed", () => {
    const flagsBase = MACROS.replace(
      'files = { "b.rs" = "macro_rules!" }\ndrop = ["a.rs"]',
      'files = { "b.rs" = "" }',
    ).replace('file = "b.rs"\nline = 1\ntext = "b.rs:1', 'file = "a.rs"\nline = 1\ntext = "a.rs:1');
    const names = (head: string) =>
      caseNames(corpusCases({ [MACROS_FILE]: flagsBase }, { [MACROS_FILE]: head }, {}));
    expect([
      names(flagsBase.replace('"a.rs" = "base"', '"a.rs" = "base"\n"c.rs" = ""')),
      names(flagsBase.replace('"a.rs" = "base"', '"a.rs" = "bake"')),
    ]).toEqual([[], ["flags a macro", "edits the base"]]);
  });

  it("gives each changed case its from, and why it isn't moved", () => {
    expect(corpusCases({}, { [MACROS_FILE]: MACROS }, {})).toEqual([
      {
        name: "flags a macro",
        from: "scripts/x.test.ts › flags",
        refusal: "scripts/x.test.ts isn't the base path of a .test.ts file the branch changed",
      },
      { name: "edits the base", from: null, refusal: null },
    ]);
  });
});

describe("movedRefusal", () => {
  it("ties a moved case to the removed test only through what that test names", () => {
    const moved = movedCase();
    expect([
      movedRefusal(moved, olds('check("b.rs")')),
      movedRefusal(moved, olds('check("read")')),
      movedRefusal(moved, olds('check("b.rs:1: defines a macro", "crates/a/src/lib.rs")')),
      movedRefusal(moved, olds("{}", 'check("b.rs")')),
      movedRefusal({ ...moved, from: "scripts/y.test.ts › flags" }, olds("{}")),
      movedRefusal({ ...moved, from: "scripts/x.test.ts › other" }, olds("{}")),
      movedRefusal({ ...moved, from: "scripts/x.test.ts" }, olds("{}")),
    ]).toEqual([
      undefined,
      "that test doesn't name b.rs, where its findings are, as a string literal, nor hold their text in its own call",
      undefined,
      "that test names none of its input paths (b.rs) as a string literal, and none of its args' strings (crates/a/src/lib.rs, read) in its own call or a helper it reaches",
      "scripts/y.test.ts isn't the base path of a .test.ts file the branch changed",
      'HEAD still has a test "other" in scripts/x.test.ts',
      "it isn't <test file> › <test title>",
    ]);
  });

  it("holds a template's text only within the last segment of a path", () => {
    expect([
      tiedBy("`crates/h/src/t${n}.rs`", "crates/h/src/t0.rs"),
      tiedBy("`crates/h/src/t${n}.rs`", "crates/h/src/t.rs"),
      tiedBy("`crates/h/src/t${n}.rs`", "crates/h/src/t0/x.rs"),
      tiedBy("`${d}/a.rs`", "x/a.rs"),
      tiedBy("`a/${n}`", "a/b"),
      tiedBy("`a/${x}-${y}.rs`", "a/x-y.rs"),
      tiedBy('"a/b"', "a/b"),
    ]).toEqual([true, false, false, false, true, true, true]);
  });
});

describe("framePath", () => {
  it("finds the file of a stack's frame, kept as written, and none for a line with no place", () => {
    expect(
      [
        "    at Object.<anonymous> (/w/a.test.ts:3:5)",
        "    at async /w/b.test.ts:10:1",
        "    at file:///w/c.test.ts:1:2",
        "    at async Promise.all (index 0)",
        "AssertionError: x",
        "    at f (/w/d (copy).test.ts:1:2)",
        "    at /w/e\r.test.ts:1:2",
        "\u00a0at /w/f.test.ts:1:2\ufeff",
        "    at /w/g.test.ts:1:x",
      ].map(framePath),
    ).toEqual([
      "/w/a.test.ts",
      "/w/b.test.ts",
      "file:///w/c.test.ts",
      undefined,
      undefined,
      undefined,
      undefined,
      "/w/f.test.ts",
      undefined,
    ]);
  });
});
