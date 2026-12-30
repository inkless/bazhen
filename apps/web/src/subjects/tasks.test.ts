// @vitest-environment happy-dom
import { act, createElement } from "react";
import { type Root, createRoot } from "react-dom/client";
import { afterEach, describe, expect, it } from "vitest";
import type { Async } from "../store/async.ts";
import { fakeSubjects, wireId } from "./subjects.fixture.ts";
import { type Tasks, useTasks } from "./tasks.ts";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const roots: Root[] = [];
afterEach(() => {
  for (const root of roots.splice(0)) act(() => root.unmount());
});

/** Renders the hook under a fake client; `tasks` is what it last gave. */
function mount() {
  const fake = fakeSubjects();
  const seen: Async<Tasks>[] = [];
  const root = createRoot(document.createElement("div"));
  roots.push(root);
  const Probe = () => {
    seen.push(useTasks());
    return null;
  };
  act(() => root.render(createElement(fake.Provide, null, createElement(Probe))));
  const tasks = () => {
    const last = seen.at(-1);
    return last?.status === "ready" ? last.data : undefined;
  };
  return { fake, tasks };
}

const held = (n: number, over: object = {}) => ({
  id: wireId("task", n),
  shortId: `LK-${n}`,
  title: `Task ${n}`,
  holders: [{ agentId: wireId("agent", n), preset: "worker" }],
  holderCount: 1,
  heldSince: "2026-12-20T10:00:00.000Z",
  parentShortId: null,
  project: "lark",
  links: [{ name: "#1", labels: [{ text: "ready", tone: "attention" }], labelCount: 3 }],
  linkCount: 1,
  ...over,
});
const available = (n: number, over: object = {}) => ({
  id: wireId("task", n),
  shortId: `LK-${n}`,
  title: `Task ${n}`,
  createdBy: null,
  createdAt: "2026-12-20T10:00:00.000Z",
  project: null,
  waitsOn: [{ id: wireId("task", 9), shortId: null, title: "Task 9", stands: "put_off" }],
  waitsOnCount: 1,
  links: [{ name: "#1", labels: [{ text: "ready", tone: "attention" }], labelCount: 3 }],
  linkCount: 1,
  ...over,
});
const finished = (n: number, over: object = {}) => ({
  id: wireId("task", n),
  shortId: `LK-${n}`,
  title: `Task ${n}`,
  outcome: "done",
  finishedAt: "2026-12-20T11:00:00.000Z",
  project: null,
  links: [{ name: "#1", labels: [{ text: "ready", tone: "attention" }], labelCount: 3 }],
  linkCount: 1,
  ...over,
});

const BODY = {
  fields: { heldCount: 140, availableCount: 1, putOffCount: 1, finishedCount: 1 },
  lists: {
    held: [held(1), held(2)],
    available: [available(3)],
    putOff: [available(7)],
    finished: [finished(4)],
  },
};

describe("useTasks", () => {
  it("holds the tasks held, free, put off and finished, and how many of each there are", () => {
    const { fake, tasks } = mount();
    act(() => fake.view(1, BODY));
    expect([fake.opened(1).view, fake.opened(1).args, tasks()]).toEqual([
      "work.tasks",
      {},
      { ...BODY.lists, ...BODY.fields },
    ]);
  });

  it("leaves out a task it can't read from each list, and gives no counts it can't", () => {
    const { fake, tasks } = mount();
    act(() =>
      fake.view(1, {
        fields: { ...BODY.fields, heldCount: "140" },
        lists: {
          held: [held(1, { holderCount: "1" }), held(2)],
          available: [available(3), available(5, { createdAt: "today" })],
          putOff: [available(8, { waitsOn: null }), available(7)],
          finished: [finished(6, { outcome: "lost" }), finished(4)],
        },
      }),
    );
    expect(tasks()).toEqual({
      held: [held(2)],
      available: [available(3)],
      putOff: [available(7)],
      finished: [finished(4)],
      heldCount: null,
      availableCount: null,
      putOffCount: null,
      finishedCount: null,
    });
  });

  it("keeps the tasks no change touched the same objects", () => {
    const { fake, tasks } = mount();
    act(() => fake.view(1, BODY));
    const before = tasks()?.held;
    act(() => fake.changes(1, [{ op: "put", list: "held", row: held(1, { title: "Renamed" }) }]));
    expect(tasks()?.held.map((row, i) => row === before?.[i])).toEqual([false, true]);
  });
});
