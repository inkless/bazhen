import { describe, expect, it } from "vitest";
import {
  LARK,
  LARK_WEB,
  UNSHOWN,
  changedFile,
  changesOf,
  repositoryOf,
} from "./changes.fixture.ts";
import { countsOf, failedIn, filesWord, readAt, rowsOf } from "./files.ts";

const row = (file: ReturnType<typeof changedFile>) =>
  rowsOf(changesOf(repositoryOf("lark", [file])))[0];

describe("rowsOf", () => {
  it("names a file by the last part of its path, over its folder", () => {
    const top = repositoryOf("lark", [...LARK.files, changedFile("README.md")]);
    expect(rowsOf(changesOf(top)).map(({ name, folder }) => [name, folder])).toEqual([
      ["step.rs", "crates/merge/src"],
      ["step.rs", "crates/merge/tests"],
      ["merging.md", "docs"],
      ["README.md", ""],
    ]);
  });

  it("names a repository, with its counts, on its first file where there are several", () => {
    const heads = [changesOf(LARK, LARK_WEB), changesOf(LARK)].map((data) =>
      rowsOf(data).map((one) => one.heads),
    );
    expect(heads).toEqual([
      [
        { name: "lark", counts: { files: 3, added: 14, removed: 5 } },
        null,
        null,
        { name: "lark-web", counts: { files: 1, added: 2, removed: 1 } },
      ],
      [null, null, null],
    ]);
  });

  it("gives the same path in two repositories two ids", () => {
    const file = changedFile("README.md");
    const rows = rowsOf(changesOf(repositoryOf("a", [file]), repositoryOf("b", [file])));
    expect(new Set(rows.map(({ id }) => id)).size).toBe(2);
  });

  it("says what a file whose lines don't show is, and which of them can be opened", () => {
    expect(rowsOf(changesOf(UNSHOWN)).map(({ instead, isClosed }) => [instead, isClosed])).toEqual([
      ["A lock file", true],
      ["Too large to show", false],
      ["Not text", false],
      ["Only its name changed", false],
      [null, false],
    ]);
  });

  it.each([
    ["added", "An empty file"],
    ["deleted", "An empty file"],
    ["modified", "Only its permissions changed"],
  ] as const)("says what an %s file without a changed line is", (change, instead) => {
    expect(row(changedFile("run.sh", [], { change }))?.instead).toBe(instead);
  });
});

it("counts lines over files, those of one that isn't text as none", () => {
  expect(countsOf(UNSHOWN.files)).toEqual({ files: 5, added: 48_211, removed: 2 });
});

it("finds the repositories that couldn't be read", () => {
  const failed = repositoryOf("lark-web", [], { failed: "it is gone" });
  expect(failedIn(changesOf(LARK, failed))).toEqual([failed]);
});

it("counts one file as one", () => {
  expect([1, 3].map(filesWord)).toEqual(["1 file", "3 files"]);
});

describe("readAt", () => {
  const placed = [
    { id: "a", top: 0 },
    { id: "b", top: 500 },
    { id: "c", top: 900 },
  ];
  const at = (top: number, pressed: string | null = null) =>
    readAt(placed, { top, height: 400, end: 1000 }, pressed);

  it("is the last file whose head has reached the top", () => {
    expect([at(0), at(499), at(500), at(600)]).toEqual(["a", "b", "b", "b"]);
  });

  it("is the one pressed near the end, which can't reach the top", () => {
    expect([at(600, "c"), at(600, "a"), at(300, "c")]).toEqual(["c", "b", "a"]);
  });

  it("is none of no files", () => {
    expect(readAt([], { top: 0, height: 400, end: 0 }, null)).toBeNull();
  });
});
