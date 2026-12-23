// @vitest-environment happy-dom
import { act, createElement } from "react";
import { type Root, createRoot } from "react-dom/client";
import { afterEach, describe, expect, it } from "vitest";
import type { Async } from "../store/async.ts";
import { fakeSubjects, wireId } from "./subjects.fixture.ts";
import { type TaskActions, type TaskInFull, useTask, useTaskActions } from "./task.ts";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const roots: Root[] = [];
afterEach(() => {
  for (const root of roots.splice(0)) act(() => root.unmount());
});

const ID = wireId("task", 1);
const AT = "2026-12-20T10:00:00.000Z";

/** Renders the hook under a fake client; `task` is what it last gave. */
function mount() {
  const fake = fakeSubjects();
  const seen: Async<TaskInFull>[] = [];
  const root = createRoot(document.createElement("div"));
  roots.push(root);
  const Probe = () => {
    seen.push(useTask(ID));
    return null;
  };
  act(() => root.render(createElement(fake.Provide, null, createElement(Probe))));
  const task = () => {
    const last = seen.at(-1);
    return last?.status === "ready" ? last.data : undefined;
  };
  return { fake, task };
}

const CARD = {
  id: ID,
  title: "Sync",
  state: "open",
  brief: "One.\nTwo.",
  briefCut: false,
  note: null,
  noteCut: false,
  ownerAgentId: null,
  parentTaskId: null,
  createdAt: AT,
  finishedAt: null,
};
const holder = (n: number, over: object = {}) => ({
  id: wireId("asgn", n),
  agentId: wireId("agent", n),
  role: "worker",
  ...over,
});
const past = (n: number, over: object = {}) => ({ ...holder(n), endReason: "unassigned", ...over });
const subtask = (n: number, over: object = {}) => ({
  id: wireId("task", n),
  title: `Task ${n}`,
  state: "open",
  ...over,
});
const note = (n: number, over: object = {}) => ({
  id: String(n),
  agentId: null,
  role: null,
  text: `Note ${n}`,
  textCut: false,
  handoff: false,
  at: AT,
  ...over,
});

const COUNTS = { holderCount: 1, pastCount: 30, subtaskCount: 1, openBelowCount: 1, noteCount: 2 };
const BODY = {
  fields: COUNTS,
  lists: {
    task: [CARD],
    holders: [holder(1)],
    past: [past(2)],
    subtasks: [subtask(2)],
    openBelow: [{ id: wireId("task", 2), title: "Task 2" }],
    notes: [note(2), note(1)],
  },
};

describe("useTask", () => {
  it("holds the task, who is and was on it, its subtasks and notes, and how many of each", () => {
    const { fake, task } = mount();
    act(() => fake.view(1, BODY));
    const { task: _, ...lists } = BODY.lists;
    expect([fake.opened(1).view, fake.opened(1).args, task()]).toEqual([
      "work.task",
      { id: ID },
      { card: CARD, ...lists, ...COUNTS },
    ]);
  });

  it("leaves out each row it can't read, and gives no counts it can't", () => {
    const { fake, task } = mount();
    act(() =>
      fake.view(1, {
        fields: { ...BODY.fields, noteCount: "2" },
        lists: {
          task: [{ ...CARD, state: "paused" }],
          holders: [holder(1, { role: 4 }), holder(3)],
          past: [past(2, { endReason: "bored" }), past(4)],
          subtasks: [subtask(2, { state: "paused" }), subtask(3)],
          openBelow: [{ id: wireId("task", 2) }, { id: wireId("task", 3), title: "Task 3" }],
          notes: [note(2, { at: "today" }), note(1)],
        },
      }),
    );
    expect(task()).toEqual({
      card: null,
      holders: [holder(3)],
      past: [past(4)],
      subtasks: [subtask(3)],
      openBelow: [{ id: wireId("task", 3), title: "Task 3" }],
      notes: [note(1)],
      holderCount: null,
      pastCount: null,
      subtaskCount: null,
      openBelowCount: null,
      noteCount: null,
    });
  });

  it("keeps the notes a new one didn't touch the same objects", () => {
    const { fake, task } = mount();
    act(() => fake.view(1, BODY));
    const before = task()?.notes;
    act(() =>
      fake.view(1, { ...BODY, lists: { ...BODY.lists, notes: [note(3), ...BODY.lists.notes] } }, 2),
    );
    expect(
      task()
        ?.notes.slice(1)
        .map((row, i) => row === before?.[i]),
    ).toEqual([true, true]);
  });
});

describe("useTaskActions", () => {
  /** What the daemon answers each path. */
  const ANSWERS = new Map<string, object>([
    ["/v1/tasks", { assignmentId: null, eventIds: [], taskId: wireId("task", 4) }],
    [`/v1/tasks/${ID}/assign`, { assignmentId: wireId("asgn", 1), eventIds: [] }],
  ]);

  const answer = (path: string) => ANSWERS.get(path) ?? { eventIds: [] };

  it("posts each action to the task's own path under the key given, and gives a new task's id", async () => {
    const fake = fakeSubjects(answer);
    const seen: TaskActions[] = [];
    const root = createRoot(document.createElement("div"));
    roots.push(root);
    const Probe = () => {
      seen.push(useTaskActions());
      return null;
    };
    act(() => root.render(createElement(fake.Provide, null, createElement(Probe))));
    const actions = seen[0];
    const asked = { title: "Sync", brief: "One." };
    const to = { agentId: wireId("agent", 1), role: "worker" };
    expect(await actions?.create(asked, "a")).toBe(wireId("task", 4));
    await actions?.assign(ID, to, "b");
    await actions?.unassign(ID, wireId("asgn", 1), "c");
    await actions?.finish(ID, "done", false, "d");
    await actions?.finish(ID, "cancelled", true, "e");
    expect(fake.sent).toEqual([
      { type: "act", path: "/v1/tasks", body: asked, key: "a" },
      { type: "act", path: `/v1/tasks/${ID}/assign`, body: to, key: "b" },
      {
        type: "act",
        path: `/v1/tasks/${ID}/unassign`,
        body: { assignmentId: wireId("asgn", 1) },
        key: "c",
      },
      { type: "act", path: `/v1/tasks/${ID}/finish`, body: { outcome: "done" }, key: "d" },
      {
        type: "act",
        path: `/v1/tasks/${ID}/finish`,
        body: { outcome: "cancelled", cascade: true },
        key: "e",
      },
    ]);
  });
});
