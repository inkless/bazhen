import { describe, expect, it } from "vitest";
import { filesIn, folderOf, NOW } from "./notebook.fixture.ts";
import { byAge, calledOf, newest, opensAt } from "./notebook.ts";

const YEARS = 60 * 24 * 365;
const paths = (files: readonly { path: string }[]) => files.map(({ path }) => path);
const task = (title: string, shortId?: string) => ({
  task: { id: "task_01900000000070008000000000000001", title, ...(shortId && { shortId }) },
});

describe("a folder's files", () => {
  const kept = filesIn("a", { "handoffs/2026-12-25.md": 0 }).map((file) => ({
    ...file,
    kept: true,
  }));

  it("are the newest first, without the old versions of any", () => {
    const files = [...kept, ...filesIn("a", { "plan.md": 60, "handoff.md": 5, "b.png": 90 })];
    expect(paths(newest(files, NOW))).toEqual(["handoff.md", "plan.md", "b.png"]);
  });

  it("keep their order when some are dated years ahead or by nothing that can be read", () => {
    const files = filesIn("a", { later: -YEARS, old: 60, soon: -1, new: 5 });
    const unread = { ...files[0]!, path: "unread", modifiedAt: "yesterday" };
    expect(paths(newest([unread, ...files], NOW))).toEqual([
      "soon",
      "new",
      "old",
      "unread",
      "later",
    ]);
  });

  it("open at the newest, and at an old version only where there is nothing else", () => {
    const files = [...kept, ...filesIn("a", { "plan.md": 60 })];
    expect([files, kept, []].map((all) => opensAt(all, NOW)?.path)).toEqual([
      "plan.md",
      "handoffs/2026-12-25.md",
      undefined,
    ]);
  });
});

describe("a folder's name", () => {
  it("is its task's, or its place in its project, or in the notebook", () => {
    const named = [
      folderOf("larkspur", "tasks/LK-214", {}, task("Keep both", "LK-214")),
      folderOf(null, "T-3", {}, task("Try the new model", "T-3")),
      folderOf("larkspur", "tasks/LK-9", {}),
      folderOf("larkspur", "", {}),
      folderOf(null, "", {}),
      folderOf(null, "", {}, { path: "" }),
    ].map(calledOf);
    expect(named).toEqual([
      { id: "LK-214", name: "Keep both" },
      { id: null, name: "Try the new model" },
      { id: null, name: "tasks/LK-9" },
      { id: null, name: "larkspur" },
      { id: null, name: "tasks" },
      { id: null, name: "Notebook" },
    ]);
  });
});

describe("every file by age", () => {
  it("has the newest first of any folder, with whose it is, and old versions after them all", () => {
    const [copy] = filesIn("projects/larkspur", { "handoffs/2026-12-25.md": 0 });
    const own = folderOf("larkspur", "", { "playbook.md": 90 });
    const folders = [
      { ...own, files: [{ ...copy!, kept: true }, ...own.files] },
      folderOf("larkspur", "tasks/LK-214", { "plan.md": 60 }, task("Keep both", "LK-214")),
      folderOf(null, "T-3", { "a b.md": 5 }, task("Try the new model", "T-3")),
    ];
    folders[2]!.files[0]!.address = "tasks/T-3/a%20b.md";
    expect(byAge(folders, NOW)).toEqual([
      {
        place: "tasks/T-3/a b.md",
        path: "a b.md",
        folder: "No project · Try the new model",
        task: "T-3",
      },
      {
        place: "projects/larkspur/tasks/LK-214/plan.md",
        path: "plan.md",
        folder: "larkspur · LK-214 Keep both",
        task: "LK-214",
      },
      {
        place: "projects/larkspur/playbook.md",
        path: "playbook.md",
        folder: "larkspur",
        task: null,
      },
      {
        place: "projects/larkspur/handoffs/2026-12-25.md",
        path: "handoffs/2026-12-25.md",
        folder: "larkspur",
        task: null,
      },
    ]);
  });
});
