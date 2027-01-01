// @vitest-environment happy-dom
import { type ReactNode, act, createElement } from "react";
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
  const draw = (node: ReactNode) =>
    act(async () => root.render(createElement(fake.Provide, null, node)));
  act(() => root.render(createElement(fake.Provide, null, createElement(Probe))));
  /** Goes elsewhere, then back to what reads the task: how that finds it on each draw. */
  const back = async () => {
    await draw(null);
    seen.length = 0;
    await draw(createElement(Probe));
    return seen.map(({ status }) => status);
  };
  const task = () => {
    const last = seen.at(-1);
    return last?.status === "ready" ? last.data : undefined;
  };
  return { fake, task, back };
}

const CARD = {
  id: ID,
  shortId: "LK-214",
  title: "Sync",
  state: "open",
  stands: "held",
  brief: "One.\nTwo.",
  briefCut: false,
  note: null,
  noteCut: false,
  createdBy: null,
  parentTaskId: null,
  parentShortId: null,
  parentTitle: null,
  project: "lark",
  lastAgentId: null,
  createdAt: AT,
  finishedAt: null,
  finishedBy: null,
};
const holder = (n: number, over: object = {}) => ({
  id: wireId("asgn", n),
  agentId: wireId("agent", n),
  preset: "worker",
  ...over,
});
const past = (n: number, over: object = {}) => ({ ...holder(n), endReason: "unassigned", ...over });
const subtask = (n: number, over: object = {}) => ({
  id: wireId("task", n),
  shortId: `LK-${n}`,
  title: `Task ${n}`,
  state: "open",
  stands: "available",
  ...over,
});
const note = (n: number, over: object = {}) => ({
  id: String(n),
  agentId: null,
  preset: null,
  text: `Note ${n}`,
  textCut: false,
  at: AT,
  ...over,
});

const link = (n: number, over: object = {}) => ({
  id: wireId("link", n),
  address: `https://code.example/${n}`,
  name: `#${n}`,
  labels: [{ text: "ready", tone: "attention" }],
  notReadSince: null,
  ...over,
});

const wait = (n: number, over: object = {}) => ({
  id: wireId("task", n),
  shortId: `LK-${n}`,
  title: `Task ${n}`,
  stands: "held",
  ...over,
});

const COUNTS = {
  holderCount: 1,
  pastCount: 30,
  subtaskCount: 1,
  subtaskDoneCount: 0,
  openBelowCount: 1,
  noteCount: 2,
  waitsOnCount: 4,
  linkCount: 12,
};
const BODY = {
  fields: COUNTS,
  lists: {
    task: [CARD],
    links: [link(1)],
    holders: [holder(1)],
    past: [past(2)],
    subtasks: [subtask(2)],
    openBelow: [{ id: wireId("task", 2), shortId: "LK-2", title: "Task 2" }],
    notes: [note(2), note(1)],
    waitsOn: [wait(3)],
  },
};

describe("useTask", () => {
  it("holds the task, its links, who is and was on it, its subtasks, its notes and what it waits for, and how many of each", () => {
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
          links: [link(1, { labels: [{ text: "ready", tone: "red" }] }), link(2)],
          holders: [holder(1, { preset: 4 }), holder(3)],
          past: [past(2, { endReason: "bored" }), past(4)],
          subtasks: [subtask(2, { state: "paused" }), subtask(3)],
          openBelow: [
            { id: wireId("task", 2) },
            { id: wireId("task", 3), shortId: null, title: "Task 3" },
          ],
          notes: [note(2, { at: "today" }), note(1)],
          waitsOn: [wait(3, { stands: "done" }), wait(4)],
        },
      }),
    );
    expect(task()).toEqual({
      card: null,
      links: [link(2)],
      holders: [holder(3)],
      past: [past(4)],
      subtasks: [subtask(3)],
      openBelow: [{ id: wireId("task", 3), shortId: null, title: "Task 3" }],
      notes: [note(1)],
      waitsOn: [wait(4)],
      holderCount: null,
      pastCount: null,
      subtaskCount: null,
      subtaskDoneCount: null,
      openBelowCount: null,
      linkCount: null,
      noteCount: null,
      waitsOnCount: null,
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

  it("has the task at once for a person who comes back to it", async () => {
    const { fake, back } = mount();
    act(() => fake.view(1, BODY));
    expect(await back()).toEqual(["ready"]);
  });
});

describe("useTaskActions", () => {
  it("posts each action to the task's own path under the key given", async () => {
    const fake = fakeSubjects(() => ({
      eventIds: [],
      assignmentId: wireId("asgn", 1),
      preset: "worker",
    }));
    const seen: TaskActions[] = [];
    const root = createRoot(document.createElement("div"));
    roots.push(root);
    const Probe = () => {
      seen.push(useTaskActions());
      return null;
    };
    act(() => root.render(createElement(fake.Provide, null, createElement(Probe))));
    const actions = seen[0];
    await actions?.cancel(ID, false, "a");
    await actions?.cancel(ID, true, "b");
    await actions?.reopen(ID, { note: "Rhyme it." }, "c");
    expect(fake.sent).toEqual([
      { type: "act", path: `/v1/tasks/${ID}/finish`, body: { outcome: "cancelled" }, key: "a" },
      {
        type: "act",
        path: `/v1/tasks/${ID}/finish`,
        body: { outcome: "cancelled", cascade: true },
        key: "b",
      },
      {
        type: "act",
        path: `/v1/tasks/${ID}/reopen`,
        body: { note: "Rhyme it." },
        key: "c",
      },
    ]);
  });
});
