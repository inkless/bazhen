import { describe, expect, it } from "vitest";
import { namedBy, placedBy } from "./place.ts";

const FILE = {
  place: "projects/larkspur/tasks/LK-214/pictures/index.html",
  path: "pictures/index.html",
  folder: "LK-214 Keep both · larkspur",
  task: "LK-214",
};

describe("how well a file fits the place typed", () => {
  it.each([
    ["LK-214/pictures/index.html", 0],
    ["/srv/notebook/projects/larkspur/tasks/LK-214/pictures/index.html", 0],
    ["LK-214 index.html", 0],
    ["LK-214/pictures", 1],
    ["pictures/index.html", 1],
    ["LK-214/pic/ind", 2],
    ["pic/ind", 2],
    ["LK-21/pictures/index.html", 3],
    ["LK-214/index.html", undefined],
    ["tures/index.html", undefined],
    ["LK-214", undefined],
    ["index.html", undefined],
    ["/", undefined],
    ["", undefined],
  ])("takes %j for %j", (typed, fit) => {
    expect(placedBy(typed)(FILE)).toBe(fit);
  });

  it("knows a task's folder by the task's number where it has another name on the disk", () => {
    const file = { ...FILE, place: "tasks/task_01a2/pictures/index.html" };
    expect(
      ["tasks/LK-214/pictures/index.html", "task_01a2/pictures/index.html"].map((typed) =>
        placedBy(typed)(file),
      ),
    ).toEqual([0, 0]);
  });
});

describe("how well a name fits what is typed", () => {
  it.each([
    ["lk214", "LK-214", 0],
    ["lk 214", "LK-214", 0],
    [" LK_214 ", "LK-214", 0],
    ["maclead", "mac-lead", 0],
    ["larkpnpm", "lark pnpm test", 1],
    ["lk21", "LK-214", 1],
    ["lead", "LK-lead", 2],
    ["c-le", "mac.lead", 2],
    ["lead lk", "LK-lead", 2],
    ["le-l", "LK-lead", 2],
    ["ead lk", "LK-lead", undefined],
    ["lead fern", "LK-lead", undefined],
    ["lk241", "LK-214", undefined],
    ["-", "LK-lead", 2],
    ["-", "lead", undefined],
    ["- lead", "LK-lead", 2],
    ["lead", "", undefined],
    [" ", "LK-lead", undefined],
  ])("finds by %j the name %j", (typed, name, fit) => {
    expect(namedBy(typed)(name)).toBe(fit);
  });
});
