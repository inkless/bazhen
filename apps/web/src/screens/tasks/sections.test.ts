import type { TaskWait } from "@bazhen/protocol/web";
import { aProject, NONE_ID, noProject } from "../../shell/projects.fixture.ts";
import { describe, expect, it } from "vitest";
import { ago } from "../fleet/fleet.fixture.ts";
import {
  type BoardSection,
  type TaskLists,
  type BoardRow,
  boardSections,
  groupsOf,
  projectSaid,
  projectsOf,
  scopedTo,
} from "./sections.ts";
import { availableTask, finishedTask, heldTask, taskAgent, taskLists } from "./tasks.fixture.ts";

/** Each section's rows as they are drawn, by id. */
const idsIn = (sections: readonly BoardSection[]) =>
  Object.fromEntries(sections.map(({ id, rows }) => [id, groupsOf(rows).map(({ row }) => row.id)]));

/** Who holds each task in progress, as it is drawn and as it is read out. */
const holders = (sections: readonly BoardSection[]) =>
  sections.flatMap(({ rows }) => rows.flatMap(({ who }) => (who === null ? [] : [who])));

/** What each task nobody holds says, those put off after the others. */
const saysOf = (over: Partial<TaskLists>) =>
  boardSections(taskLists(over), [])
    .filter(({ id }) => id === "available" || id === "backlog")
    .flatMap(({ rows }) => rows.map(({ says }) => says));

describe("boardSections", () => {
  it("puts each task in the group of its own state, whatever the agents on it are at", () => {
    const sections = boardSections(
      taskLists({
        held: [heldTask("busy", ["busy"]), heldTask("both", ["busy", "asks"])],
        available: [availableTask("free")],
        putOff: [availableTask("later")],
        finished: [finishedTask("shipped")],
      }),
      [taskAgent("busy"), taskAgent("asks")],
    );
    expect(Object.entries(idsIn(sections))).toEqual([
      ["progress", ["busy", "both"]],
      ["available", ["free"]],
      ["backlog", ["later"]],
      ["done", ["shipped"]],
    ]);
  });

  it("names every listed agent on a task, counts the rest, and ages it from when it was given", () => {
    const task = { ...heldTask("t", ["LK-1", "rev", "gone"], 2), shortId: "LK-1" };
    const [progress] = boardSections(taskLists({ held: [task] }), [
      taskAgent("LK-1"),
      taskAgent("rev"),
    ]);
    expect(progress?.rows).toEqual([
      {
        id: "t",
        shortId: "LK-1",
        title: "Task t",
        who: { drawn: "@LK-1, @rev and 3 more", said: "agent LK-1, agent rev and 3 more" },
        says: null,
        at: ago(240),
        project: "lark",
        links: [],
        linkCount: 0,
      },
    ]);
  });

  it("says the agents holding a task aren't listed only when it has read the fleet", () => {
    const tasks = taskLists({ held: [heldTask("one", ["gone"]), heldTask("two", ["gone"], 1)] });
    expect(holders(boardSections(tasks, [])).map(({ drawn }) => drawn)).toEqual([
      "An agent that isn't listed",
      "2 agents that aren't listed",
    ]);
    expect(holders(boardSections(tasks, undefined)).map(({ drawn }) => drawn)).toEqual([
      "An agent",
      "2 agents",
    ]);
  });

  it("counts every task of a list the view cut short, and of no other", () => {
    const sections = boardSections(
      taskLists({
        held: [heldTask("h", ["busy"])],
        heldCount: 140,
        available: [availableTask("a")],
        putOff: [availableTask("p")],
        putOffCount: 70,
        finished: [finishedTask("f")],
        finishedCount: null,
      }),
      [taskAgent("busy")],
    );
    expect(sections.map(({ id, cut }) => [id, cut])).toEqual([
      ["progress", { read: 1, of: 140 }],
      ["available", null],
      ["backlog", { read: 1, of: 70 }],
      ["done", null],
    ]);
  });
});

describe("a task nobody holds", () => {
  it("names what it waits on by its short id, or its title with none, and says where each stands", () => {
    const waitsOn: TaskWait[] = [
      { id: "worked", shortId: "LK-7", title: "The rail", stands: "held" },
      { id: "free", shortId: null, title: "The docs", stands: "available" },
    ];
    const put: TaskWait = { id: "put", shortId: "LK-8", title: "The export", stands: "put_off" };
    expect(
      saysOf({
        available: [availableTask("a", { waitsOn, waitsOnCount: 4 })],
        putOff: [availableTask("b", { waitsOn: [put], waitsOnCount: 1 })],
      }),
    ).toEqual([
      "waits on LK-7 (in progress), The docs (available) and 2 more",
      "in the backlog, waits on LK-8 (in the backlog)",
    ]);
  });

  it("says whether it is ready to start or in the backlog when it waits on none", () => {
    expect(saysOf({ available: [availableTask("a")], putOff: [availableTask("b")] })).toEqual([
      "ready to start",
      "in the backlog",
    ]);
  });
});

/** In an order that is no alphabet's, one with another case than its tasks have. */
const PROJECTS = [aProject("lark"), noProject(), aProject("wren"), aProject("Fern")];

describe("the projects of a board", () => {
  const sections = boardSections(
    taskLists({
      held: [heldTask("h-lark", ["one"]), { ...heldTask("h-fern", ["one"]), project: "fern" }],
      available: [availableTask("a-fern", { project: "fern" }), availableTask("a-none")],
      putOff: [availableTask("p-fern", { project: "fern" })],
      finished: [
        finishedTask("f-fern", { project: "fern" }),
        finishedTask("f-none"),
        finishedTask("f-gone", { project: "birch" }),
      ],
    }),
    [taskAgent("one")],
  );

  it("switches among the projects the tasks are in, in their order, and where the app is", () => {
    const offered = [undefined, "proj-wren"].map((startsIn) =>
      projectsOf(sections, PROJECTS, startsIn).map(({ name }) => name),
    );
    expect(offered).toEqual([
      ["lark", "No project", "Fern"],
      ["lark", "No project", "wren", "Fern"],
    ]);
  });

  it("keeps the project's own tasks in every group, whoever holds them", () => {
    expect(idsIn(scopedTo(sections, PROJECTS, "proj-Fern"))).toEqual({
      progress: ["h-fern"],
      available: ["a-fern"],
      backlog: ["p-fern"],
      done: ["f-fern"],
    });
  });

  it("has under No project the tasks of none, and of one that is a project no more", () => {
    expect(idsIn(scopedTo(sections, PROJECTS, NONE_ID))).toEqual({
      progress: [],
      available: ["a-none"],
      backlog: [],
      done: ["f-none", "f-gone"],
    });
  });
});

describe("projectSaid", () => {
  const row = { id: "a", shortId: null, title: "a", who: null, says: null, at: null };
  const unlinked = { ...row, links: [], linkCount: 0 };
  const said = (over: Pick<BoardRow, "project" | "ended">) =>
    projectSaid({ ...unlinked, ...over }, PROJECTS);

  it("names a task's project as it is called now, and one gone only of a finished task", () => {
    const names = [
      said({ project: "fern" }),
      said({ project: null }),
      said({ project: "birch" }),
      said({ project: "birch", ended: "done" }),
    ];
    expect(names).toEqual(["Fern", null, null, "birch"]);
  });
});
