import { describe, expect, it } from "vitest";
import { wireId } from "../../subjects/subjects.fixture.ts";
import { agentOf, agentsIn, endOf } from "./known.ts";
import {
  endedAgent,
  holderRow,
  namesOf,
  noteRow,
  pageAgent,
  pastRow,
  readTask,
} from "./tasks.fixture.ts";

const id = (n: number) => wireId("agent", n);
const LIVE = pageAgent(id(1));
const known = {
  fleet: new Map([[id(1), LIVE]]),
  names: namesOf([endedAgent(1), endedAgent(2), endedAgent(3, "failed")], 4),
};

describe("agentsIn", () => {
  it("has each agent a task's page names: on it, before, in its notes, and who finished it", () => {
    const task = readTask({
      card: { finishedBy: { agentId: id(4) } },
      holders: [holderRow(1)],
      past: [pastRow(2, null)],
      notes: [noteRow(1), noteRow(2, { agentId: id(3) })],
    });
    expect([
      agentsIn(task),
      agentsIn(readTask({ card: { finishedBy: { agentId: null } } })),
    ]).toEqual([[1, 2, 3, 4].map(id), []]);
  });
});

describe("agentOf", () => {
  it("goes by the fleet first, and tells one Bazhen has no agent for from one not known yet", () => {
    expect([1, 2, 4, 5].map((n) => agentOf(id(n), known))).toEqual([
      LIVE,
      endedAgent(2),
      null,
      undefined,
    ]);
  });
});

describe("endOf", () => {
  it("says how an agent ended, and nothing of one that hasn't or isn't known", () => {
    expect([1, 2, 3, 4, 5].map((n) => endOf(id(n), known))).toEqual([
      null,
      "closed",
      "failed to start",
      null,
      null,
    ]);
  });
});
