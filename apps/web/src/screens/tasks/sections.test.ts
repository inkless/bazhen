import type { TaskWait } from "@bazhen/protocol/web";
import { describe, expect, it } from "vitest";
import { ago } from "../fleet/fleet.fixture.ts";
import {
  type BoardSection,
  type TaskLists,
  boardSections,
  groupsOf,
  projectsOf,
  scopedTo,
} from "./sections.ts";
import { availableTask, finishedTask, heldTask, taskAgent, taskLists } from "./tasks.fixture.ts";

/** Each section's rows as they are drawn, by id. */
const idsIn = (sections: readonly BoardSection[]) =>
  Object.fromEntries(sections.map(({ id, rows }) => [id, groupsOf(rows).map(({ row }) => row.id)]));

const heldRows = (sections: readonly BoardSection[]) =>
  sections.filter(({ id }) => id === "needs" || id === "progress").flatMap(({ rows }) => rows);

const wholeOf = (sections: readonly BoardSection[]) =>
  Object.fromEntries(sections.map(({ id, isWhole }) => [id, isWhole]));

const said = (sections: readonly BoardSection[]) =>
  heldRows(sections).map(({ who, lead }) => [who, lead]);

/** What each task nobody holds says, those put off after the others. */
const saysOf = (over: Partial<TaskLists>) =>
  boardSections(taskLists(over), [taskAgent("busy"), taskAgent("asks", { needsYou: true })])
    .filter(({ id }) => id === "available" || id === "backlog")
    .flatMap(({ rows }) => rows.map(({ says }) => says));

describe("boardSections", () => {
  it("puts a held task in Needs you when the lamp of any agent holding it says so", () => {
    const sections = boardSections(
      taskLists({
        held: [
          heldTask("busy", ["busy"]),
          heldTask("over", ["over"]),
          heldTask("both", ["busy", "asks"]),
        ],
        available: [availableTask("free")],
        finished: [finishedTask("shipped")],
      }),
      [
        taskAgent("busy"),
        taskAgent("asks", { activity: "needs_approval" }),
        taskAgent("over", { state: "closed", needsYou: true }),
      ],
    );
    expect(idsIn(sections)).toEqual({
      needs: ["both"],
      progress: ["busy", "over"],
      available: ["free"],
      backlog: [],
      done: ["shipped"],
    });
  });

  it("puts every held task in progress, and none for sure in Needs you, with no fleet read", () => {
    const sections = boardSections(taskLists({ held: [heldTask("t", ["asks"])] }), undefined);
    expect(idsIn(sections)).toMatchObject({ needs: [], progress: ["t"] });
    expect(wholeOf(sections)).toMatchObject({ needs: false, progress: true });
  });

  it("leads a task with the agent that needs you, then names the others and counts the rest", () => {
    const [row] = heldRows(
      boardSections(taskLists({ held: [heldTask("t", ["busy", "asks", "gone"], 2)] }), [
        taskAgent("busy"),
        taskAgent("asks", {
          needsYou: true,
          headline: { text: "May I push?", at: ago(40) },
        }),
      ]),
    );
    expect(row).toEqual({
      id: "t",
      title: "Task t",
      who: "asks, busy and 3 more",
      lead: { lamp: "needs-you", word: "needs you" },
      says: "May I push?",
      at: ago(40),
      project: "lark",
    });
  });

  it("says the agents holding a task aren't listed only when it has read the fleet", () => {
    const tasks = taskLists({ held: [heldTask("one", ["gone"]), heldTask("two", ["gone"], 1)] });
    expect(said(boardSections(tasks, []))).toEqual([
      ["An agent that isn't listed", null],
      ["2 agents that aren't listed", null],
    ]);
    expect(said(boardSections(tasks, undefined))).toEqual([
      ["An agent", null],
      ["2 agents", null],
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
      ["needs", null],
      ["progress", { read: 1, of: 140 }],
      ["available", null],
      ["backlog", { read: 1, of: 70 }],
      ["done", null],
    ]);
    expect(wholeOf(sections)).toEqual({
      needs: false,
      progress: false,
      available: true,
      backlog: false,
      done: true,
    });
  });
});

describe("a task nobody holds", () => {
  it("says what it waits on, and where each of those stands as the board draws it", () => {
    const waitsOn: TaskWait[] = [
      { id: "asked", shortId: null, title: "The schema", stands: "held" },
      { id: "worked", shortId: null, title: "The rail", stands: "held" },
      { id: "free", shortId: null, title: "The docs", stands: "available" },
    ];
    const held = [heldTask("asked", ["asks"]), heldTask("worked", ["busy"])];
    const put: TaskWait = { id: "put", shortId: null, title: "The export", stands: "put_off" };
    expect(
      saysOf({
        held,
        available: [availableTask("a", { waitsOn, waitsOnCount: 5 })],
        putOff: [availableTask("b", { waitsOn: [put], waitsOnCount: 1 })],
      }),
    ).toEqual([
      "waits on The schema (needs you), The rail (in progress), The docs (available) and 2 more",
      "in the backlog, waits on The export (in the backlog)",
    ]);
  });

  it("says whether it is ready to start or in the backlog when it waits on none", () => {
    expect(saysOf({ available: [availableTask("a")], putOff: [availableTask("b")] })).toEqual([
      "ready to start",
      "in the backlog",
    ]);
  });
});

describe("scopedTo", () => {
  const sections = boardSections(
    taskLists({
      held: [heldTask("h-lark", ["one"]), { ...heldTask("h-fern", ["one"]), project: "fern" }],
      available: [availableTask("a-fern", { project: "fern" }), availableTask("a-none")],
      putOff: [availableTask("p-fern", { project: "fern" })],
      finished: [finishedTask("f-fern", { project: "fern" }), finishedTask("f-none")],
    }),
    [taskAgent("one")],
  );

  it("keeps the project's own tasks in every group, whoever holds them", () => {
    expect(projectsOf(sections)).toEqual(["fern", "lark"]);
    expect(idsIn(scopedTo(sections, "fern"))).toEqual({
      needs: [],
      progress: ["h-fern"],
      available: ["a-fern"],
      backlog: ["p-fern"],
      done: ["f-fern"],
    });
  });

  it("still counts the tasks that are in no project", () => {
    expect(scopedTo(sections, "fern").map(({ unplaced }) => unplaced)).toEqual([0, 0, 1, 0, 1]);
  });
});
