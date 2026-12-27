import { describe, expect, it } from "vitest";
import {
  LARK,
  LARK_WEB,
  UNSHOWN,
  changedFile,
  changesOf,
  repositoryOf,
} from "./changes.fixture.ts";
import {
  countsOf,
  failedIn,
  fileId,
  filesWord,
  movedTo,
  readAt,
  rowsOf,
  unlisted,
} from "./files.ts";

const row = (file: ReturnType<typeof changedFile>) =>
  rowsOf(changesOf(repositoryOf("lark", [file])))[0];

const fileAt = (path: string, repository = LARK.folder) => ({ repository, path });

describe("unlisted", () => {
  it("is each file that isn't among the changes, once", () => {
    const files = [
      fileAt("docs/merging.md"),
      fileAt("a.ts"),
      fileAt("a.ts"),
      fileAt("docs/merging.md", "/b"),
    ];
    expect(unlisted(changesOf(LARK), files)).toEqual([
      fileAt("a.ts"),
      fileAt("docs/merging.md", "/b"),
    ]);
  });
});

describe("movedTo", () => {
  const renamed = { ...changedFile("new.ts"), from: "old.ts" };

  it.each([
    ["its new path", [renamed], "old.ts", "new.ts"],
    [
      "itself while a file still has its name",
      [renamed, changedFile("old.ts")],
      "old.ts",
      "old.ts",
    ],
    ["itself where nothing was renamed", [changedFile("b.ts")], "old.ts", "old.ts"],
  ])("puts a file at %s", (_, files, was, now) => {
    expect(movedTo(changesOf(repositoryOf("lark", files)), fileAt(was)).path).toBe(now);
  });

  it("knows no file of another repository", () => {
    const changes = changesOf(repositoryOf("lark", [renamed]));
    expect(movedTo(changes, fileAt("old.ts", "/elsewhere")).path).toBe("old.ts");
  });
});

describe("rowsOf", () => {
  it("lists a kept file after its repository's own, or under a repository no longer there", () => {
    const failed = repositoryOf("lark-web", [], { failed: "git took too long" });
    const kept = [
      { repository: LARK.folder, path: "src/a.ts" },
      { repository: failed.folder, path: "b.ts" },
      { repository: "/home/ada/src/old", path: "c.ts" },
    ];
    const rows = rowsOf(changesOf(LARK, failed), kept);
    expect(rows.map(({ id, name, instead, heads }) => [id, name, instead, heads?.name])).toEqual([
      [rows[0]?.id, "step.rs", null, "lark"],
      [rows[1]?.id, "step.rs", null, undefined],
      [rows[2]?.id, "merging.md", null, undefined],
      [
        fileId({ repository: LARK.folder, path: "src/a.ts" }),
        "a.ts",
        "No longer changed",
        undefined,
      ],
      [
        fileId({ repository: failed.folder, path: "b.ts" }),
        "b.ts",
        "Can't be read now",
        "lark-web",
      ],
      [
        fileId({ repository: "/home/ada/src/old", path: "c.ts" }),
        "c.ts",
        "No longer changed",
        "old",
      ],
    ]);
  });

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
