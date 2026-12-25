// @vitest-environment happy-dom
import { act, createElement } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, describe, expect, it } from "vitest";
import { NOW } from "../fleet/fleet.fixture.ts";
import { TaskBoard, type TaskBoardProps } from "./TaskBoard.tsx";
import { availableTask, finishedTask, heldTask, taskAgent, taskLists } from "./tasks.fixture.ts";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

let unmount = () => {};
afterEach(() => unmount());

function board(props: Omit<TaskBoardProps, "now">) {
  const element = document.createElement("div");
  document.body.append(element);
  const root = createRoot(element);
  const render = (next: Omit<TaskBoardProps, "now">) =>
    act(() => root.render(createElement(TaskBoard, { ...next, now: NOW })));
  render(props);
  unmount = () => {
    act(() => root.unmount());
    element.remove();
  };
  const texts = (selector: string) =>
    [...element.querySelectorAll(selector)].map((e) => e.textContent ?? "");
  const pick = (label: string) => {
    const radio = [...element.querySelectorAll("label")].find((l) => l.textContent === label);
    if (radio === undefined) throw new Error(`no project "${label}"`);
    act(() => radio.click());
  };
  return { element, render, texts, pick };
}

const two = {
  tasks: taskLists({
    held: [heldTask("lark", ["lark-1"]), heldTask("fern", ["fern-1"])],
    available: [availableTask("free")],
    finished: [finishedTask("over", { outcome: "cancelled" })],
  }),
  agents: [taskAgent("lark-1"), taskAgent("fern-1", { project: "fern", needsYou: true })],
};

/** Presses `key` where focus is, giving the text of what holds focus after. */
function press(key: string) {
  const event = new KeyboardEvent("keydown", { key, bubbles: true, cancelable: true });
  act(() => void document.activeElement?.dispatchEvent(event));
  return document.activeElement?.textContent;
}

const TITLE = ".task-row-title";
const NOTE = ".task-section > p";

describe("TaskBoard", () => {
  it("links every held task to the task itself, by its title, its agent and the agent's state", () => {
    const { element } = board({ ...two, tasks: taskLists({ held: two.tasks.held }) });
    const links = [...element.querySelectorAll("a")].map((a) => [
      a.getAttribute("href"),
      a.getAttribute("aria-label"),
      a.textContent,
    ]);
    expect(links).toEqual([
      ["/tasks/fern", "Task fern, fern-1, needs you", "Task fern"],
      ["/tasks/lark", "Task lark, lark-1, working", "Task lark"],
    ]);
  });

  it("links a task no listed agent holds to the task itself", () => {
    const { element } = board({
      tasks: taskLists({
        held: [heldTask("gone", ["ended"])],
        available: [availableTask("free")],
        finished: [finishedTask("over")],
      }),
      agents: [],
    });
    expect([...element.querySelectorAll("a")].map((a) => a.getAttribute("href"))).toEqual([
      "/tasks/gone",
      "/tasks/free",
      "/tasks/over",
    ]);
  });

  it("moves by J and K among every task, once each", () => {
    const { element } = board(two);
    element.querySelector<HTMLElement>(".bz-scroll-pane")?.focus();
    expect(["j", "j", "j", "j", "j", "k"].map(press)).toEqual([
      "Task fern",
      "Task lark",
      "Task free",
      "Task over",
      "Task fern",
      "Task over",
    ]);
  });

  it("draws a subtask under its parent where both need you or neither does, each counted", () => {
    const { element, texts } = board({
      tasks: taskLists({
        held: [
          { ...heldTask("early", ["lark-1"]), parentTaskId: "lead" },
          heldTask("alone", ["lark-1"]),
          heldTask("lead", ["lark-1"]),
          { ...heldTask("asks", ["fern-1"]), parentTaskId: "lead" },
          { ...heldTask("deep", ["lark-1"]), parentTaskId: "asks" },
          { ...heldTask("also", ["fern-1"]), parentTaskId: "asks" },
        ],
      }),
      agents: two.agents,
    });
    const under = [...element.querySelectorAll("ul ul")].map((list) => [
      list.getAttribute("aria-label"),
      list.closest("li")?.querySelector(TITLE)?.textContent,
    ]);
    expect([texts(TITLE), under, texts(".task-section-count").slice(0, 2)]).toEqual([
      ["Task asks", "Task also", "Task alone", "Task lead", "Task early", "Task deep"],
      [
        ["Subtasks of Task asks", "Task asks"],
        ["Subtasks of Task lead", "Task lead"],
      ],
      ["2", "4"],
    ]);
  });

  it("draws a subtask by itself while its parent isn't among the tasks drawn", () => {
    const { element, texts, pick } = board({
      agents: [taskAgent("lark-1"), taskAgent("fern-1", { project: "fern" })],
      tasks: taskLists({
        held: [
          { ...heldTask("lost", ["fern-1"]), parentTaskId: "gone" },
          heldTask("lark", ["lark-1"]),
          { ...heldTask("fern", ["fern-1"]), parentTaskId: "lark" },
        ],
      }),
    });
    const all = [texts(TITLE), element.querySelectorAll("ul ul").length];
    pick("fern");
    expect([all, [texts(TITLE), element.querySelectorAll("ul ul").length]]).toEqual([
      [["Task lost", "Task lark", "Task fern"], 1],
      [["Task lost", "Task fern"], 0],
    ]);
  });

  it("draws every section, and says so where one is empty", () => {
    const { texts } = board({ tasks: taskLists(), agents: [] });
    expect(texts(".task-section-head")).toEqual([
      "Needs you0A person decides next",
      "In progress0An agent holds it",
      "Available0",
      "Done, last 24 hours0",
    ]);
    expect(texts(NOTE)).toEqual([
      "No task waits on you.",
      "No task is being worked on.",
      "No task is waiting to start.",
      "Nothing finished in the last 24 hours.",
    ]);
  });

  it("draws a count in its section's tone only where there is a task to count", () => {
    const { element } = board({ ...two, tasks: { ...two.tasks, finished: [] } });
    const counts = [...element.querySelectorAll<HTMLElement>(".task-section-count")];
    expect(counts.map((e) => e.dataset.tone)).toEqual([
      "attention",
      "accent",
      "neutral",
      "neutral",
    ]);
  });

  it("says how many tasks a list cut short is of, never that it has none", () => {
    const { texts } = board({ ...two, tasks: { ...two.tasks, heldCount: 140 }, agents: [] });
    expect(texts(".task-section-count")).toEqual(["0+", "2+", "1", "1"]);
    expect(texts(NOTE)).toEqual([
      "Not every task could be checked.",
      "Only the oldest 2 of 140 tasks an agent holds were read.",
    ]);
  });

  it("says that no task waits on you only when it knows every agent on one, as they are now", () => {
    const calm = { tasks: taskLists({ held: [heldTask("t", ["lark-1"])] }), agents: two.agents };
    const said = (props: Partial<TaskBoardProps>) => {
      const { texts } = board({ ...calm, ...props });
      const [first] = texts(NOTE);
      unmount();
      return first;
    };
    const held = (agents: string[], more?: number) =>
      said({ tasks: taskLists({ held: [heldTask("t", agents, more)] }) });
    const UNSURE = "Not every task could be checked.";
    expect(said({})).toBe("No task waits on you.");
    expect(said({ tasks: taskLists(), agents: undefined })).toBe("No task waits on you.");
    expect([
      said({ agents: undefined }),
      said({ isStale: true }),
      held(["lark-1", "gone"]),
      held(["lark-1"], 1),
    ]).toEqual([UNSURE, UNSURE, UNSURE, UNSURE]);
  });

  it("keeps focus on a task as it moves to another group, and in the pane once it has gone", () => {
    const { element, render } = board(two);
    element.querySelector<HTMLElement>('a[href="/tasks/lark"]')?.focus();
    render({ ...two, agents: [taskAgent("lark-1", { needsYou: true }), taskAgent("fern-1")] });
    expect(document.activeElement?.textContent).toBe("Task lark");
    expect(press("j")).toBe("Task fern");
    render({ ...two, tasks: taskLists({ available: two.tasks.available }) });
    expect(document.activeElement).toBe(element.querySelector(".bz-scroll-pane"));
  });

  it("says how and when a finished task ended, in place of its age", () => {
    const finished = [finishedTask("a"), finishedTask("b", { outcome: "cancelled" })];
    const { texts } = board({ tasks: taskLists({ finished }), agents: [] });
    expect([texts(".task-row-says"), texts(".task-row-age")]).toEqual([
      ["done 2h ago", "cancelled 2h ago"],
      [],
    ]);
  });

  it("says a cut list's total is of all projects' tasks while it draws one's", () => {
    const { texts, pick } = board({ ...two, tasks: { ...two.tasks, heldCount: 140 } });
    pick("fern");
    expect(texts(NOTE)).toContain(
      "Only the oldest 2 of 140 tasks an agent holds in all projects were read.",
    );
  });

  it("draws one project's tasks once picked, and says which it leaves out for naming none", () => {
    const { texts, pick } = board(two);
    pick("fern");
    expect(texts(TITLE)).toEqual(["Task fern"]);
    expect(texts(NOTE)).toEqual([
      "No task is being worked on.",
      "1 with no project is under All projects.",
      "1 with no project is under All projects.",
    ]);
  });

  it("draws every project's tasks again once the picked one has none left", () => {
    const { texts, pick, render } = board(two);
    pick("fern");
    render({ ...two, tasks: { ...two.tasks, held: two.tasks.held.slice(0, 1) } });
    expect(texts(TITLE)).toEqual(["Task lark", "Task free", "Task over"]);
  });

  it("names each task's project only where the board has several", () => {
    const says = ".task-row-says";
    expect(board(two).texts(says)[0]).toMatch(/^fern · /);
    unmount();
    expect(board({ ...two, agents: two.agents.slice(0, 1) }).texts(says)[0]).toMatch(/^Writing/);
  });
});
