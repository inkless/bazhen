import { describe, expect, it } from "vitest";
import { linksOf } from "./links.ts";

/** Where `to` leads from a folder of `files`, each by its path, one marked `*` holding old versions. */
const led = (files: readonly string[], to: string, mayBeMore = false) =>
  linksOf(
    files.map((file) => [file.replace(/\*$/, ""), file.endsWith("*")]),
    mayBeMore,
  ).routeTo(to);

describe("linksOf", () => {
  it("leads to a file of the folder, and to any that may be elsewhere in the notebook", () => {
    expect(["a/b.md", "c/d.md", "top.md"].map((to) => led(["a/b.md"], to))).toEqual(
      ["a/b.md", "c/d.md", "top.md"].map((path) => ({ name: "notebook-file", path })),
    );
  });

  it("leads nowhere to a file the folder would list, unless the list may not be whole", () => {
    expect([led(["a/b.md"], "a/gone.md"), led(["a/b.md"], "a/gone.md", true)]).toEqual([
      undefined,
      { name: "notebook-file", path: "a/gone.md" },
    ]);
  });

  it("leads nowhere to a folder", () => {
    expect([led(["a/b/c.md"], "a/b"), led(["a/b/c.md"], ""), led(["a/b/c.md"], "a", true)]).toEqual(
      [undefined, undefined, undefined],
    );
  });

  it("doesn't take the folder that old versions are kept in for one whose files are all listed", () => {
    expect(led(["a/b.md", "kept/b.1.md*"], "kept/other.md")).toEqual({
      name: "notebook-file",
      path: "kept/other.md",
    });
  });
});
