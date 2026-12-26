// @vitest-environment happy-dom
import { type ReactNode, act, createElement } from "react";
import { type Root, createRoot } from "react-dom/client";
import { afterEach, describe, expect, it } from "vitest";
import type { ViewBody } from "@bazhen/protocol/web";
import type { Async } from "../store/async.ts";
import { type Fleet, type HeldTask, useAgentTasks, useFleet, useTasksOf } from "./fleet.ts";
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
  const draw = (node: ReactNode) =>
    act(async () => root.render(createElement(fake.Provide, null, node)));
  act(() => root.render(createElement(fake.Provide, null, createElement(Probe))));
  /** Goes elsewhere, then back to what reads it. */
  const back = async () => {
    await draw(null);
    seen.length = 0;
    await draw(createElement(Probe));
  };
  return { fake, seen, back };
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
  it("holds the groups, the live agents and how many there are, and nothing of the ended", () => {
    const { fake, seen } = mount(() => useFleet());
    act(() => fake.view(1, BODY));
    expect([fake.opened(1).view, fake.opened(1).args, fleetOf(seen)]).toEqual([
      "agents",
      { live: 200, ended: 0 },
      { groups: [GROUP], agents: [agent(2), agent(1)], liveCount: 2 },
    ]);
  });

  it("leaves out an agent it can't read, and gives no counts it can't, and still the rest", () => {
    const { fake, seen } = mount(() => useFleet());
    const agents = [agent(2, { state: "dreaming" }), agent(1)];
    act(() => fake.view(1, { fields: { liveCount: "2" }, lists: { ...BODY.lists, agents } }));
    const fleet = fleetOf(seen);
    expect([fleet?.agents, fleet?.liveCount]).toEqual([[agent(1)], null]);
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

/** What the hook asks for agent 1, and gives of `body`. */
const tasksOf = (body: ViewBody) => {
  const { fake, seen } = mount(() => useTasksOf(wireId("agent", 1)));
  act(() => fake.view(1, body));
  const live = seen.at(-1);
  const said = live?.status === "ready" ? live.data : undefined;
  const { view, args } = fake.opened(1);
  return { asked: [view, args], held: said?.held, last: said?.last };
};

describe("useTasksOf", () => {
  it("asks for that agent's alone, and gives every task it holds in the order they were given", () => {
    const { asked, held, last } = tasksOf(
      assigned(assignment(1, 1, "Sync", "LK-214"), assignment(3, 1, "Ship")),
    );
    expect([asked, held?.map(({ shortId, title }) => [shortId, title]), last]).toEqual([
      ["work.assignments", { agent: wireId("agent", 1) }],
      [
        ["LK-214", "Sync"],
        [null, "Ship"],
      ],
      null,
    ]);
  });

  it("gives the task it finished last, and none where this build can't read it", () => {
    const { lists, fields } = assigned();
    const row = assignment(1, 1, "Sync", "LK-214");
    const said = [row, { ...row, title: 7 }].map(
      (last) => tasksOf({ lists, fields: { ...fields, last } }).last?.title,
    );
    expect(said).toEqual(["Sync", undefined]);
  });

  it("has them at once for a person who comes back to the agent", async () => {
    const { fake, seen, back } = mount(() => useTasksOf(wireId("agent", 1)));
    act(() => fake.view(1, assigned(assignment(1, 1, "Sync"))));
    await back();
    expect(seen.map(({ status }) => status)).toEqual(["ready"]);
  });
});
