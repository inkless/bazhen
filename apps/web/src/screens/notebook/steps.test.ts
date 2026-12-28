import { describe, expect, it } from "vitest";
import type { NotebookFolder } from "../../subjects/task-files.ts";
import { wireId } from "../../subjects/subjects.fixture.ts";
import { foldersTo, isIn, stepsTo } from "./steps.ts";

const steps = (over: Partial<NotebookFolder>) =>
  stepsTo({
    files: [],
    more: false,
    path: "",
    below: "",
    project: null,
    task: null,
    ...over,
  }).map(({ name, path }) => [name, path]);

const task = { id: wireId("task", 1), shortId: "LK-9", title: "Keep the cart" };

describe("stepsTo", () => {
  it("goes down to the task, else to the project, else to the folder at the top", () => {
    expect(
      steps({ path: "projects/anns-20a2/tasks/LK-9", below: "tasks/LK-9", project: "Ann's", task }),
    ).toEqual([
      ["Notebook", ""],
      ["Ann's", "projects/anns-20a2"],
      ["LK-9", "projects/anns-20a2/tasks/LK-9"],
    ]);
    expect(steps({ path: "projects/lark/research", below: "research", project: "lark" })).toEqual([
      ["Notebook", ""],
      ["lark", "projects/lark"],
    ]);
    expect(steps({ path: "projects/lark", project: "lark" }).at(-1)).toEqual([
      "lark",
      "projects/lark",
    ]);
    expect(steps({ path: "tasks/LK-9", below: "tasks/LK-9", task }).at(-1)).toEqual([
      "LK-9",
      "tasks/LK-9",
    ]);
    expect(steps({ path: "reading/2026", below: "reading/2026" }).at(-1)).toEqual([
      "reading",
      "reading",
    ]);
    expect(steps({})).toEqual([["Notebook", ""]]);
  });
});

describe("foldersTo", () => {
  it("are those between the top and the page, from the top down", () => {
    expect(foldersTo("", "a/b/c.md")).toEqual(["a/", "a/b/"]);
    expect(foldersTo("a", "a/b/c.md")).toEqual(["a/b/"]);
    expect([
      foldersTo("a/b", "a/b/c.md"),
      foldersTo("x", "a/b/c.md"),
      foldersTo("", "c.md"),
    ]).toEqual([[], [], []]);
  });
});

describe("isIn", () => {
  it("takes a folder whose name only starts the same for another", () => {
    expect([isIn("a/b.md", "a"), isIn("ab/c.md", "a"), isIn("c.md", "")]).toEqual([
      true,
      false,
      true,
    ]);
  });
});
