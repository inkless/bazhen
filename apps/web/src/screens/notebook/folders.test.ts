import { describe, expect, it } from "vitest";
import { type Picked, projectsOf, shownOf } from "./folders.ts";
import { filesIn, folderOf, NOW } from "../../subjects/notebook.fixture.ts";

const YEARS = 60 * 24 * 365;

describe("the folders shown", () => {
  const folders = [
    folderOf("larkspur", "", { "playbook.md": 9000 }),
    folderOf("larkspur", "tasks/LK-214", { "plan.md": 60 }),
    folderOf("quince", "", { "letter.md": 30 }),
    folderOf(null, "T-3", { "notes.md": 50 }),
    folderOf("larkspur", "research", { "sync.html": 5, "old.md": 9999 }),
  ];
  const shown = (picked: Picked) => shownOf(folders, picked, NOW).map(({ path }) => path);

  it("are one project's by their newest file, after the project's own", () => {
    expect(shown({ project: "larkspur" })).toEqual([
      "projects/larkspur",
      "projects/larkspur/research",
      "projects/larkspur/tasks/LK-214",
    ]);
  });

  it("are every project's by their newest file alone, or those in no project", () => {
    expect(shown("all")).toEqual([
      "projects/larkspur/research",
      "projects/quince",
      "tasks/T-3",
      "projects/larkspur/tasks/LK-214",
      "projects/larkspur",
    ]);
    expect(shown("none")).toEqual(["tasks/T-3"]);
  });

  it("put no folder first for an old version or a file dated years ahead", () => {
    const [plain] = filesIn("a", { "2026-12-25.md": 0 });
    const copies = folderOf("p", "copies", {}, { files: [{ ...plain!, kept: true }] });
    const all = [copies, folderOf("p", "ahead", { a: -YEARS }), folderOf("p", "now", { b: 50 })];
    expect(shownOf(all, "all", NOW).map(({ below }) => below)).toEqual(["now", "copies", "ahead"]);
  });
});

/** The names of the projects that may be picked, null for no project. */
const offered = (...given: Parameters<typeof projectsOf>) =>
  projectsOf(...given).map((one) => (one === "none" ? null : one.project));

describe("the projects to pick from", () => {
  const some = ["quince", "gone", "early"].map((project) => folderOf(project, "", {}));
  const all = [...some, folderOf(null, "T-3", {})];

  it("are those with a folder in the app's order, then any only the notebook has", () => {
    expect(offered(all, [null, "larkspur", "quince"], "all")).toEqual([
      null,
      "quince",
      "early",
      "gone",
    ]);
  });

  it("end in no project where the app doesn't place it, and leave it out where it has no folder", () => {
    expect(offered(all, ["quince"], "all")).toEqual(["quince", "early", "gone", null]);
    expect(offered(some, ["quince", null], "all")).toEqual(["quince", "early", "gone"]);
  });

  it("keep the one picked, though it has no folder", () => {
    expect(offered(some, ["larkspur", "quince"], { project: "larkspur" })[0]).toBe("larkspur");
    expect(offered(some, [], "none")).toEqual(["early", "gone", "quince", null]);
  });
});
