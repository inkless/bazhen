import { describe, expect, it } from "vitest";
import { found, MOST_FOUND, type Picked, projectsOf, shownOf } from "./folders.ts";
import { filesIn, folderOf, NOW } from "../../subjects/notebook.fixture.ts";

const YEARS = 60 * 24 * 365;
const paths = (files: readonly { path: string }[]) => files.map(({ path }) => path);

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

/** A folder of `count` files, each with an f in its name. */
const many = (count: number) =>
  folderOf("p", "many", Object.fromEntries(Array.from({ length: count }, (_, n) => [`f${n}`, n])));

/** How many files with an f in their name are found, and whether there are more. */
const countIn = (folders: Parameters<typeof found>[0]) => {
  const all = found(folders, "f", NOW);
  return [all.folders.flatMap(({ files }) => files).length, all.isCut];
};

describe("a search", () => {
  const research = folderOf("larkspur", "research", { "sync-options.html": 120, "map.md": 5 });

  it("finds files by a part of their path there, in capitals or not, and no folder without one", () => {
    const other = folderOf("larkspur", "sync", { "plan.md": 1 });
    const { folders, isCut } = found([other, research], " SYNC ", NOW);
    expect(folders.map(({ folder, files }) => [folder.below, paths(files)])).toEqual([
      ["research", ["sync-options.html"]],
    ]);
    expect(isCut).toBe(false);
  });

  it("finds old versions after the files themselves", () => {
    const [copy] = filesIn("a", { "handoffs/2026-12-25.md": 0 });
    const files = [{ ...copy!, kept: true }, ...filesIn("a", { "handoff.md": 60 })];
    const { folders } = found([{ ...research, files }], "handoff", NOW);
    expect(folders.map((one) => paths(one.files))).toEqual([
      ["handoff.md", "handoffs/2026-12-25.md"],
    ]);
  });

  it("stops at so many files and says so, but not at exactly as many", () => {
    expect(countIn([many(MOST_FOUND)])).toEqual([MOST_FOUND, false]);
    expect(countIn([many(MOST_FOUND), folderOf("p", "b", { f: 1 })])).toEqual([MOST_FOUND, true]);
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
