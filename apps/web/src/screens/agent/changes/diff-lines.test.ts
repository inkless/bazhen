import { describe, expect, it } from "vitest";
import { changedFile } from "./changes.fixture.ts";
import { diffLines, found, lineName, linesWord, quoted, spanOf } from "./diff-lines.ts";

type Lines = NonNullable<Parameters<typeof changedFile>[1]>;

/** The lines of a diff that says `lines` from line `from`. */
const linesOf = (lines: Lines, from = 1) =>
  diffLines(changedFile("a.ts", lines, { from }).text ?? "");

const FILE = { repository: "/src/lark", path: "a.ts" };

/** Lines `from` to `to` of `lines` as quoted. */
function quote(lines: Lines, from: number, to = from) {
  const made = quoted(FILE, linesOf(lines), { from, to });
  if (made === null) throw new Error("no such lines");
  return made;
}

const added = (said: string): Lines[number] => ["+", said];

const BEFORE: Lines = [
  [" ", "for (const one of all) {"],
  ["-", "  old(one);"],
  ["+", "  now(one);"],
  [" ", "}"],
  [" ", "if (last) {"],
  ["+", "  end();"],
  [" ", "}"],
];

describe("diffLines", () => {
  it("numbers old and new lines apart, through every hunk", () => {
    const text = [
      "diff --git a/a b/a",
      "--- a/a",
      "+++ b/a",
      "@@ -3,2 +3,3 @@ fn main",
      " kept",
      "-old",
      "+one",
      "+two",
      "@@ -20 +21 @@",
      "--- a comment",
      "+++ a comment",
      "\\ No newline at end of file",
      "",
    ].join("\n");
    expect(diffLines(text)).toEqual([
      { side: "additions", line: 3, marked: " kept" },
      { side: "deletions", line: 4, marked: "-old" },
      { side: "additions", line: 4, marked: "+one" },
      { side: "additions", line: 5, marked: "+two" },
      { side: "deletions", line: 20, marked: "--- a comment" },
      { side: "additions", line: 21, marked: "+++ a comment" },
    ]);
  });
});

describe("spanOf", () => {
  it.each([
    ["down", 0, 2],
    ["up", 2, 0],
  ] as const)("runs in the diff's order when it is picked %s", (_, a, b) => {
    const at = [
      { side: "additions", line: 1 },
      { side: "deletions", line: 2 },
      { side: "additions", line: 2 },
    ] as const;
    expect(spanOf(linesOf(BEFORE), at[a], at[b])).toEqual({ from: 0, to: 2 });
  });

  it("is none where a line isn't there", () => {
    const at = { side: "additions", line: 99 } as const;
    expect(spanOf(linesOf(BEFORE), at, at)).toBeNull();
  });
});

describe("found", () => {
  it("finds lines that haven't moved", () => {
    expect(found(linesOf(BEFORE), quote(BEFORE, 1, 2))).toEqual({ from: 1, to: 2 });
  });

  it("follows lines that moved down", () => {
    const now: Lines = [["+", "// new"], ["+", "// too"], ...BEFORE];
    expect(found(linesOf(now), quote(BEFORE, 1, 2))).toEqual({ from: 3, to: 4 });
  });

  it("tells one closing brace from another by the lines around it", () => {
    const now: Lines = [["+", "if (first) {"], ["+", "}"], ...BEFORE];
    expect([3, 6].map((at) => found(linesOf(now), quote(BEFORE, at))?.from)).toEqual([5, 8]);
  });

  const BLOCK: Lines = ["a", "b", "c", "d", "e", "f", "g"].map((said) => ["+", said]);

  it("tells places that say all the same by their order, wherever they have moved", () => {
    const twice = [...BLOCK, ...BLOCK];
    const now: Lines = [...["1", "2", "3", "4", "5", "6", "7"].map(added), ...twice];
    expect([3, 10].map((at) => found(linesOf(now), quote(twice, at))?.from)).toEqual([10, 17]);
  });

  it("takes no other place that says all the same once its own has changed", () => {
    const now: Lines = [...BLOCK.slice(0, 3), ["+", "other"], ...BLOCK.slice(4), ...BLOCK];
    expect(found(linesOf(now), quote([...BLOCK, ...BLOCK], 3))).toBeNull();
  });

  it("follows its lines while all those on one side of them are the same", () => {
    const now: Lines = [["+", "1"], ["+", "2"], ["+", "3"], ...BLOCK.slice(3)];
    expect(found(linesOf(now), quote(BLOCK, 3))).toEqual({ from: 3, to: 3 });
  });

  it.each<[string, Lines]>([
    [
      "a brace",
      [
        ["+", "function two() {"],
        ["+", "  return null;"],
        ["+", "}"],
      ],
    ],
    [
      "braces and a blank line",
      [
        ["+", "  if (b) {"],
        ["+", "  return null;"],
        ["+", "}"],
        ["+", ""],
        ["+", "}"],
      ],
    ],
    [
      "the line before it",
      [
        ["+", "function one() {"],
        ["+", "  return null;"],
        ["+", "done();"],
      ],
    ],
  ])("takes no other line that says the same beside %s", (_, now) => {
    const was: Lines = [
      ["+", "function one() {"],
      ["+", "  return null;"],
      ["+", "}"],
      ["+", ""],
      ["+", "}"],
    ];
    expect(found(linesOf(now), quote(was, 1))).toBeNull();
  });

  it("knows a line that is in the base by now, but no removed line for an added one", () => {
    const at = quote([["+", "now(one);"]], 0);
    expect(([" ", "-"] as const).map((mark) => found(linesOf([[mark, "now(one);"]]), at))).toEqual([
      { from: 0, to: 0 },
      null,
    ]);
  });

  it("finds nothing once one of the lines has changed", () => {
    const now: Lines = [
      [" ", "for (const one of all) {"],
      ["-", "  old(one);"],
      ["+", "  other(one);"],
      [" ", "}"],
    ];
    expect(found(linesOf(now), quote(BEFORE, 1, 2))).toBeNull();
  });

  it("takes no other brace for one that is gone", () => {
    const now: Lines = [
      ["+", "else {"],
      ["+", "}"],
      ["+", "done();"],
    ];
    expect(found(linesOf(now), quote(BEFORE, 3))).toBeNull();
  });
});

describe("words", () => {
  it.each([
    [2, 2, "line 2"],
    [2, 5, "lines 2 to 5"],
    [1, 2, "old line 2 to new line 2"],
  ])("names the lines picked by their numbers", (from, to, words) => {
    expect(linesWord(quote(BEFORE, from, to))).toBe(words);
  });

  it("says a line's number, what became of it and what it says", () => {
    expect(
      linesOf([
        [" ", "  kept"],
        ["-", "old"],
        ["+", ""],
      ]).map(lineName),
    ).toEqual(["Line 1: kept", "Line 2, removed: old", "Line 2, added: blank"]);
  });
});
