// @vitest-environment happy-dom
import { act, createElement } from "react";
import { type Root, createRoot } from "react-dom/client";
import { afterEach, describe, expect, it } from "vitest";
import type { Async } from "../store/async.ts";
import { type Fleet, type HeldTask, useAgentTasks, useFleet, useTasksHeld } from "./fleet.ts";
import { taskName } from "./tasks.ts";
import { fakeSubjects, wireId } from "./subjects.fixture.ts";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const roots: Root[] = [];
afterEach(() => {
  for (const root of roots.splice(0)) act(() => root.unmount());
});

/** Renders `use` under a fake client, keeping what it gives on each draw. */
function mount<T>(use: () => T) {
  const fake = fakeSubjects();
  const seen: T[] = [];
  const root = createRoot(document.createElement("div"));
  roots.push(root);
  const Probe = () => {
    seen.push(use());
    return null;
  };
  act(() => root.render(createElement(fake.Provide, null, createElement(Probe))));
  return { fake, seen };
}

const agent = (n: number, over: object = {}) => ({
  id: wireId("agent", n),
  label: `lark-${n}`,
  name: `lark-${n}`,
  project: "lark",
  harness: "claude-code",
  state: "running",
  activity: "working",
  needsYou: false,
  shells: { total: 0, busy: 0 },
  startOverdueAt: null,
  startPhase: null,
  headline: null,
  stateChangedAt: "2026-12-20T10:00:00.000Z",
  contextUsedPercent: 41,
  model: null,
  labels: { role: "worker" },
  ...over,
});

const GROUP = {
  id: "group_1",
  environmentId: wireId("env", 1),
  project: "lark",
  agentIds: [wireId("agent", 2), wireId("agent", 1)],
};

const BODY = {
  fields: { liveCount: 2, endedCount: 7 },
  lists: {
    groups: [GROUP],
    agents: [agent(2), agent(1)],
    ended: [agent(3, { state: "closed" })],
  },
};

const fleetOf = (seen: Async<Fleet>[]) => {
  const last = seen.at(-1);
  return last?.status === "ready" ? last.data : undefined;
};

describe("useFleet", () => {
  it("holds the groups, the live agents, the ended ones and how many of each there are", () => {
    const { fake, seen } = mount(() => useFleet());
    act(() => fake.view(1, BODY));
    expect([fake.opened(1).view, fake.opened(1).args, fleetOf(seen)]).toEqual([
      "agents",
      { live: 200, ended: 0 },
      { ...BODY.lists, ...BODY.fields },
    ]);
  });

  it("asks for as many live and ended agents as it is told", () => {
    const { fake } = mount(() => useFleet({ live: 0, ended: 20 }));
    expect(fake.opened(1).args).toEqual({ live: 0, ended: 20 });
  });

  it("leaves out an agent it can't read, and gives no counts it can't, and still the rest", () => {
    const { fake, seen } = mount(() => useFleet());
    const agents = [agent(2, { state: "dreaming" }), agent(1)];
    act(() => fake.view(1, { fields: { liveCount: "2" }, lists: { ...BODY.lists, agents } }));
    const fleet = fleetOf(seen);
    expect([fleet?.agents, fleet?.liveCount, fleet?.endedCount]).toEqual([[agent(1)], null, null]);
  });

  it("leaves out an ended agent it can't read, keeping the daemon's order of the rest", () => {
    const { fake, seen } = mount(() => useFleet({ live: 0, ended: 20 }));
    const ended = [agent(5), agent(4, { state: "dreaming" }), agent(3)];
    act(() => fake.view(1, { ...BODY, lists: { ...BODY.lists, ended } }));
    expect(fleetOf(seen)?.ended).toEqual([agent(5), agent(3)]);
  });

  it("keeps the agents no change touched the same objects", () => {
    const { fake, seen } = mount(() => useFleet());
    act(() => fake.view(1, BODY));
    const before = fleetOf(seen)?.agents;
    act(() => fake.changes(1, [{ op: "put", list: "agents", row: agent(1, { needsYou: true }) }]));
    const after = fleetOf(seen)?.agents;
    expect(after?.map((row, i) => row === before?.[i])).toEqual([true, false]);
  });
});

const assignment = (n: number, holder: number, title: string, shortId: string | null = null) => ({
  id: wireId("asgn", n),
  agentId: wireId("agent", holder),
  taskId: wireId("task", n),
  shortId,
  title,
  role: "worker",
});

const assigned = (...assignments: object[]) => ({
  fields: { openTasks: assignments.length, assignmentCount: assignments.length },
  lists: { assignments: assignments.map((row) => ({ ...row })) },
});

const entriesOf = (seen: ReadonlyMap<string, HeldTask>[]) =>
  [...(seen.at(-1) ?? [])].map(([id, task]) => [id, taskName(task)]);

/** The tasks beside rows that are as new as they can be. */
const namesBeside = () => useAgentTasks({ status: "ready", data: null, stale: false });

describe("useAgentTasks", () => {
  it("names the task of an agent that holds one, and none for an agent that holds several", () => {
    const { fake, seen } = mount(namesBeside);
    const held = [assignment(1, 1, "Sync"), assignment(2, 2, "Merge"), assignment(3, 2, "Ship")];
    act(() => fake.view(1, assigned(...held, assignment(4, 2, "Tag"))));
    expect([fake.opened(1).view, entriesOf(seen)]).toEqual([
      "work.assignments",
      [[wireId("agent", 1), "Sync"]],
    ]);
  });

  it("names none for the last agent of a list cut short, which may hold more", () => {
    const { fake, seen } = mount(namesBeside);
    const { lists } = assigned(assignment(1, 1, "Sync"), assignment(2, 2, "Merge"));
    act(() => fake.view(1, { fields: { openTasks: 3, assignmentCount: 3 }, lists }));
    expect(entriesOf(seen)).toEqual([[wireId("agent", 1), "Sync"]]);
  });

  it("names none for an agent with a task it can't read beside the one it can", () => {
    const { fake, seen } = mount(namesBeside);
    const odd = { ...assignment(2, 1, "Merge"), title: 7 };
    act(() => fake.view(1, assigned(assignment(1, 1, "Sync"), odd, assignment(3, 2, "Ship"))));
    expect(entriesOf(seen)).toEqual([[wireId("agent", 2), "Ship"]]);
  });

  it("names none once its view failed, as it may be older than the rows beside it", () => {
    const { fake, seen } = mount(namesBeside);
    act(() => fake.view(1, assigned(assignment(1, 1, "Sync"))));
    const before = entriesOf(seen);
    act(() => fake.gone(1, "unavailable"));
    expect([before, entriesOf(seen)]).toEqual([[[wireId("agent", 1), "Sync"]], []]);
  });

  it("names none while loading or where no layer serves the tasks", () => {
    const { fake, seen } = mount(namesBeside);
    act(() => fake.gone(1, "unknown_view"));
    expect([seen[0]?.size, seen.at(-1)?.size]).toEqual([0, 0]);
  });
});

describe("useTasksHeld", () => {
  it("gives every task the agent holds, with its short id, and none of another's", () => {
    const { fake, seen } = mount(() => useTasksHeld(wireId("agent", 1)));
    const held = [assignment(1, 1, "Sync", "LK-214"), assignment(2, 2, "Merge", "LK-7")];
    act(() => fake.view(1, assigned(...held, assignment(3, 1, "Ship"))));
    expect(seen.at(-1)?.map(({ shortId, title }) => [shortId, title])).toEqual([
      ["LK-214", "Sync"],
      [null, "Ship"],
    ]);
  });
});
