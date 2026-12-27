import type { TaskWait } from "@bazhen/protocol/web";
import { describe, expect, it } from "vitest";
import { aProject, noProject } from "../../shell/projects.fixture.ts";
import { ago } from "../fleet/fleet.fixture.ts";
import { listedTasks, type Stood } from "./board.fixture.ts";
import { type BoardRow, type TaskAgent, projectSaid, rowsOf } from "./sections.ts";
import { availableTask, heldTask, taskAgent } from "./tasks.fixture.ts";

const rows = (stood: Stood, agents?: readonly TaskAgent[]) => rowsOf(listedTasks(stood), agents);

describe("a task in progress", () => {
  it("names every listed agent on it, counts the rest, and is aged from when it was given", () => {
    const task = { ...heldTask("t", ["LK-1", "rev", "gone"], 2), shortId: "LK-1" };
    expect(rows({ held: [task] }, [taskAgent("LK-1"), taskAgent("rev")])).toEqual([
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

  it("says the agents holding it aren't listed only when the fleet was read", () => {
    const held = [heldTask("one", ["gone"]), heldTask("two", ["gone"], 1)];
    const holders = (agents?: readonly TaskAgent[]) =>
      rows({ held }, agents).map(({ who }) => who?.drawn);
    expect([holders([]), holders()]).toEqual([
      ["An agent that isn't listed", "2 agents that aren't listed"],
      ["An agent", "2 agents"],
    ]);
  });
});

const saysOf = (stood: Stood) => rows(stood).map(({ says }) => says);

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
      "waits on LK-8 (put off)",
    ]);
  });

  it("says it is ready to start when it waits on none, unless it is put off", () => {
    expect(saysOf({ available: [availableTask("a")], putOff: [availableTask("b")] })).toEqual([
      "ready to start",
      null,
    ]);
  });
});

/** One with another case than its tasks have. */
const PROJECTS = [aProject("lark"), noProject(), aProject("wren"), aProject("Fern")];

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
