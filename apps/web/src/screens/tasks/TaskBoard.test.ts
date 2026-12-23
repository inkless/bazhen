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
  it("links a held task to its agent, by the task, the agent and its state, then to the task", () => {
    const { element } = board({ ...two, tasks: taskLists({ held: two.tasks.held }) });
    const links = [...element.querySelectorAll("a")].map((a) => [
      a.getAttribute("href"),
      a.getAttribute("aria-label"),
      a.textContent,
    ]);
    expect(links).toEqual([
      ["/agents/fern-1", "Task fern, fern-1, needs you", "Task fern"],
      ["/tasks/fern", "Open task Task fern", "Open task"],
      ["/agents/lark-1", "Task lark, lark-1, working", "Task lark"],
      ["/tasks/lark", "Open task Task lark", "Open task"],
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

  it("draws every section, and says so where one is empty", () => {
    const { texts } = board({ tasks: taskLists(), agents: [] });
    expect(texts("h2")).toEqual([
      "Needs you",
      "In progress",
      "Available",
      "Finished, last 24 hours",
    ]);
    expect(texts(NOTE)).toEqual([
      "Nothing waits on you.",
      "No task is being worked on.",
      "Nothing is ready to claim.",
      "Nothing finished in the last 24 hours.",
    ]);
  });

  it("says how many tasks a list cut short is of, never that it has none", () => {
    const { texts } = board({ ...two, tasks: { ...two.tasks, heldCount: 140 }, agents: [] });
    expect(texts(".task-section-count")).toEqual(["0+", "2+", "1", "1"]);
    expect(texts(NOTE)).toEqual([
      "Only the oldest 2 of 140 held tasks were read.",
      "Only the oldest 2 of 140 held tasks were read.",
    ]);
  });

  it("says a cut list's total is of all projects' tasks while it draws one's", () => {
    const { texts, pick } = board({ ...two, tasks: { ...two.tasks, heldCount: 140 } });
    pick("fern");
    expect(texts(NOTE).slice(0, 2)).toEqual([
      "Only the oldest 2 of 140 held tasks in all projects were read.",
      "Only the oldest 2 of 140 held tasks in all projects were read.",
    ]);
  });

  it("never says nothing waits on you while the fleet can't be read, unless no task is held", () => {
    const { texts, render } = board({ tasks: two.tasks });
    expect(texts(".task-section-count")).toEqual(["2", "1", "1"]);
    expect(texts(NOTE)).toEqual(["Can't tell until the agents are read."]);
    render({ tasks: taskLists() });
    expect(texts(".task-section-count")).toEqual(["0", "0", "0", "0"]);
    expect(texts(NOTE)[0]).toBe("Nothing waits on you.");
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
