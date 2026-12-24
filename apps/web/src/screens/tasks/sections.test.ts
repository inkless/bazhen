import { describe, expect, it } from "vitest";
import { ago } from "../fleet/fleet.fixture.ts";
import { type BoardSection, boardSections, groupsOf, projectsOf, scopedTo } from "./sections.ts";
import { availableTask, finishedTask, heldTask, taskAgent, taskLists } from "./tasks.fixture.ts";

/** Each section's rows as they are drawn, by id. */
const idsIn = (sections: readonly BoardSection[]) =>
  Object.fromEntries(sections.map(({ id, rows }) => [id, groupsOf(rows).map(({ row }) => row.id)]));

const heldRows = (sections: readonly BoardSection[]) =>
  sections.filter(({ id }) => id === "working").flatMap(({ rows }) => rows);

const said = (sections: readonly BoardSection[]) =>
  heldRows(sections).map(({ who, lead }) => [who, lead]);

describe("boardSections", () => {
  it("puts a held task first when the lamp of any agent holding it says it needs you", () => {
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
      working: ["both", "busy", "over"],
      free: ["free"],
      done: ["shipped"],
    });
  });

  it("says of a finished task only that it was cancelled", () => {
    const finished = [finishedTask("a"), finishedTask("b", { outcome: "cancelled" })];
    const rows = boardSections(taskLists({ finished }), []).at(-1)?.rows;
    expect(rows?.map(({ says }) => says)).toEqual([null, "cancelled"]);
  });

  it("leads a task with the agent that needs you, then names the others and counts the rest", () => {
    const [row] = heldRows(
      boardSections(taskLists({ held: [heldTask("t", ["busy", "asks", "gone"], 2)] }), [
        taskAgent("busy"),
        taskAgent("asks", {
          needsYou: true,
          headline: { text: "May I push?", at: ago(40) },
          project: "fern",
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
      project: "fern",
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
        finished: [finishedTask("f")],
        finishedCount: null,
      }),
      [taskAgent("busy")],
    );
    expect(sections.map(({ id, cut }) => [id, cut])).toEqual([
      ["working", { read: 1, of: 140 }],
      ["free", null],
      ["done", null],
    ]);
  });
});

describe("scopedTo", () => {
  const sections = boardSections(
    taskLists({
      held: [heldTask("h-lark", ["lark-1"]), heldTask("h-fern", ["fern-1"])],
      available: [availableTask("a-fern", { ownerAgentId: "fern-1" }), availableTask("a-human")],
      finished: [finishedTask("f")],
    }),
    [taskAgent("lark-1"), taskAgent("fern-1", { project: "fern" })],
  );

  it("keeps the tasks whose holder, or whose owner when nobody holds them, is in the project", () => {
    expect(projectsOf(sections)).toEqual(["fern", "lark"]);
    expect(idsIn(scopedTo(sections, "fern"))).toEqual({
      working: ["h-fern"],
      free: ["a-fern"],
      done: [],
    });
  });

  it("still counts the tasks no project is named for", () => {
    expect(scopedTo(sections, "fern").map(({ unplaced }) => unplaced)).toEqual([0, 1, 1]);
  });
});
