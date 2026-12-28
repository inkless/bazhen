import type { PageTreeRow } from "@bazhen/web-ui/PageTree.tsx";
import { describe, expect, it } from "vitest";
import { fileRow, folderRow, type Held, levelAt } from "../../subjects/notebook-level.fixture.ts";
import type { Levels } from "../../subjects/notebook-level.ts";
import { wireId } from "../../subjects/subjects.fixture.ts";
import { foldersRead, standingOf, type Top, treeRows } from "./tree.ts";

const read = (held: Readonly<Record<string, Held>>, most?: number): Levels["levels"] =>
  new Map(
    Object.keys(held).map((path) => [
      path,
      { status: "ready", data: levelAt(held, path, null, most) },
    ]),
  );

/** Each row in one line, those of an open folder set in under it. */
const drawn = (rows: readonly PageTreeRow[], open: ReadonlySet<string>, by = ""): string[] =>
  rows.flatMap((row) => [
    `${by}${[row.is, row.lead, row.label, row.aside].filter(Boolean).join(" ")}`,
    ...(row.is === "folder" && open.has(row.id) ? drawn(row.rows, open, `${by}  `) : []),
  ]);

/** The ids of the folders that hold the page that is open, however deep. */
const holdingIn = (rows: readonly PageTreeRow[]): string[] =>
  rows.flatMap((row) =>
    row.is === "folder" ? [...(row.holdsCurrent ? [row.id] : []), ...holdingIn(row.rows)] : [],
  );

const rowsOf = (top: Top, levels: Levels["levels"], ...folders: string[]) => {
  const open = new Set(folders);
  return drawn(treeRows({ top, levels, open }), open);
};

const task = (n: number, title: string) => ({
  task: { id: wireId("task", n), shortId: `LK-${n}`, title },
});

const ALL = { at: "" } as const;

describe("treeRows", () => {
  it("has every project where the folder of projects would be, then what is in none", () => {
    const levels = read({
      "": [folderRow("notes"), folderRow("projects"), folderRow("tasks"), fileRow("a.md")],
      projects: [folderRow("projects/anns-20a2", { project: "Ann's" }), folderRow("projects/old")],
    });
    expect(rowsOf(ALL, levels)).toEqual([
      "folder Ann's",
      "folder old",
      "folder notes",
      "folder tasks",
      "page a.md",
    ]);
    expect(rowsOf({ at: "", without: "projects" }, levels)).toEqual([
      "folder notes",
      "folder tasks",
      "page a.md",
    ]);
  });

  it("says nothing of projects where there are none", () => {
    const levels: Levels["levels"] = new Map([
      ...read({ "": [folderRow("notes")] }),
      ["projects", { status: "failed", message: "no such folder", code: "not_found" }] as const,
    ]);
    expect(rowsOf(ALL, levels)).toEqual(["folder notes"]);
    const none = read({ "": [folderRow("notes")], projects: [] });
    expect(rowsOf(ALL, none)).toEqual(["folder notes"]);
  });

  it("has an open folder's own rows under it, a task's folder by its number and title", () => {
    const levels = read({
      p: [folderRow("p/tasks"), fileRow("p/plan.md")],
      "p/tasks": [folderRow("p/tasks/LK-9", task(9, "Keep the cart")), folderRow("p/tasks/LK-8")],
    });
    expect(rowsOf({ at: "p" }, levels)).toEqual(["folder tasks", "page plan.md"]);
    expect(rowsOf({ at: "p" }, levels, "p/tasks/")).toEqual([
      "folder tasks",
      "  folder LK-9 Keep the cart",
      "  folder LK-8",
      "page plan.md",
    ]);
  });

  it("says of a folder what keeps it from having rows", () => {
    const levels = new Map([
      ...read({
        p: ["a", "b", "c", "d"].map((name) => folderRow(`p/${name}`)),
        "p/a": [],
        "p/b": { rows: [], hidden: true },
      }),
      ["p/c", { status: "failed", message: "the disk is gone" }] as const,
    ]);
    expect(rowsOf({ at: "p" }, levels, "p/a/", "p/b/", "p/c/", "p/d/")).toEqual([
      "folder a",
      "  note Empty",
      "folder b",
      "  note Only hidden files",
      "folder c",
      "  note Couldn't read it: the disk is gone",
      "folder d",
      "  note Loading",
    ]);
  });

  it("names a folder that tools fill, which doesn't open", () => {
    const levels = read({ p: [folderRow("p/venv", { kind: "leftOut" })] });
    expect(rowsOf({ at: "p" }, levels, "p/venv/")).toEqual(["off venv not shown"]);
  });

  it("offers what is left of a folder, the older of tasks", () => {
    const levels = read(
      {
        p: Array.from({ length: 303 }, (_, i) => fileRow(`p/${i}.md`)),
        "p/tasks": Array.from({ length: 4 }, (_, i) => folderRow(`p/tasks/LK-${i}`, task(i, "T"))),
      },
      2,
    );
    expect(rowsOf({ at: "p" }, levels).at(-1)).toBe("action Show 200 more of 301");
    expect(rowsOf({ at: "p/tasks" }, levels).at(-1)).toBe("action Show 2 older of 2");
  });

  it("says when a folder holds more names than are ever read", () => {
    const levels = read({ p: { rows: [fileRow("p/a.md")], of: { cut: true } } });
    expect(rowsOf({ at: "p" }, levels)).toEqual([
      "page a.md",
      "note There may be more than these.",
    ]);
  });
});

describe("treeRows beside a page", () => {
  it("tells the closed folder that leads to the page, and none that is open or only begins alike", () => {
    const levels = read({
      tasks: [folderRow("tasks/LK-1"), folderRow("tasks/LK-10"), folderRow("tasks/LK-2")],
      "tasks/LK-1": [folderRow("tasks/LK-1/img"), fileRow("tasks/LK-1/a.md")],
    });
    const top = { at: "tasks" };
    const holding = (...folders: string[]) => {
      const open = new Set(folders);
      return holdingIn(treeRows({ top, levels, open, place: "tasks/LK-1/img/b.png" }));
    };
    expect(holding()).toEqual(["tasks/LK-1/"]);
    expect(holding("tasks/LK-1/")).toEqual(["tasks/LK-1/img/"]);
    expect(holding("tasks/LK-1/", "tasks/LK-1/img/")).toEqual([]);
  });
});

describe("the rows of a folder that can't be read again", () => {
  it("stand with why after them, and with what shows more of them", () => {
    const data = levelAt({ p: [fileRow("p/a.md"), fileRow("p/b.md")] }, "p", null, 1);
    const levels = new Map([["p", { status: "failed", message: "why", data } as const]]);
    const rows = treeRows({ top: { at: "p" }, levels, open: new Set() });
    expect(rows.map(({ is, label }) => [is, label])).toEqual([
      ["page", "a.md"],
      ["action", "Show 1 more"],
      ["note", "Couldn't read it again: why"],
    ]);
  });
});

describe("foldersRead", () => {
  it("are the top, and each open folder all of whose folders above are open too", () => {
    const open = ["p/tasks/", "p/tasks/LK-9/", "p/notes/deep/", "q/"];
    expect(foldersRead({ at: "p" }, new Set(open))).toEqual(["p", "p/tasks", "p/tasks/LK-9"]);
    expect(foldersRead({ at: "p/tasks" }, new Set(open))).toEqual(["p/tasks", "p/tasks/LK-9"]);
  });

  it("are the projects too where those stand in the notebook's own place", () => {
    const open = new Set(["projects/lark/", "projects/lark/tasks/", "notes/"]);
    expect(foldersRead(ALL, open)).toEqual([
      "",
      "projects",
      "projects/lark",
      "projects/lark/tasks",
      "notes",
    ]);
    expect(foldersRead({ at: "", without: "projects" }, open)).toEqual(["", "notes"]);
  });
});

describe("standingOf", () => {
  it("is being read until all of its top is, and then has something or nothing", () => {
    const [none, some] = [read({ "": [folderRow("projects")], projects: [] }), read({ "": [] })];
    expect(standingOf(ALL, none)).toBe("nothing");
    expect(standingOf(ALL, some)).toBe("reading");
    expect(standingOf({ at: "", without: "projects" }, some)).toBe("nothing");
    expect(standingOf(ALL, read({ "": [], projects: [folderRow("projects/a")] }))).toBe(
      "something",
    );
  });

  it("is being read while the projects are, which stand before what is read already", () => {
    expect(standingOf(ALL, read({ "": [folderRow("projects"), folderRow("tasks")] }))).toBe(
      "reading",
    );
  });

  it("has nothing where the folder isn't there, and says any other reason", () => {
    const why = { status: "failed", message: "why" } as const;
    const missing = new Map([["p", { ...why, code: "not_found" }]]);
    expect(standingOf({ at: "p" }, missing)).toBe("nothing");
    expect(standingOf({ at: "p" }, new Map([["p", why]]))).toEqual({ why: "why" });
  });
});
