// @vitest-environment happy-dom
import { act, createElement } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, describe, expect, it } from "vitest";
import { NOW } from "../fleet/fleet.fixture.ts";
import { TaskBoard, type TaskBoardProps } from "./TaskBoard.tsx";
import {
  availableTask,
  finishedTask,
  heldTask,
  linked,
  taskAgent,
  taskLists,
} from "./tasks.fixture.ts";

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
    held: [heldTask("lark", ["lark-1"]), { ...heldTask("fern", ["fern-1"]), project: "fern" }],
    available: [availableTask("free")],
    finished: [finishedTask("over", { outcome: "cancelled" })],
  }),
  agents: [taskAgent("lark-1"), taskAgent("fern-1")],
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
  it("links every held task to the task itself, by its title and its agent", () => {
    const { element } = board({ ...two, tasks: taskLists({ held: two.tasks.held }) });
    const links = [...element.querySelectorAll("a")].map((a) => [
      a.getAttribute("href"),
      a.getAttribute("aria-label"),
      a.textContent,
    ]);
    expect(links).toEqual([
      ["/tasks/lark", "Task lark, agent lark-1", "Task lark"],
      ["/tasks/fern", "Task fern, agent fern-1", "Task fern"],
    ]);
  });

  it("draws each task's short id before its title, names its link by both, and names its agent too", () => {
    const { element, texts } = board({
      tasks: taskLists({
        held: [{ ...heldTask("held", ["LK-1"]), shortId: "LK-1" }],
        available: [availableTask("free", { shortId: "LK-2" }), availableTask("bare")],
        putOff: [availableTask("put", { shortId: "LK-3" })],
        finished: [finishedTask("over", { shortId: "LK-4" })],
      }),
      agents: [taskAgent("LK-1")],
    });
    const show = [...element.querySelectorAll("button")].find((b) =>
      b.textContent?.startsWith("Show 1 more"),
    );
    act(() => show?.click());
    expect([
      texts(".task-row-id"),
      [...element.querySelectorAll(TITLE)].map((a) => a.getAttribute("aria-label")),
      texts(".task-row-who"),
    ]).toEqual([
      ["LK-1", "LK-2", "LK-3", "LK-4"],
      [
        "LK-1 Task held, agent LK-1",
        "LK-2 Task free",
        "Task bare",
        "LK-3 Task put",
        "LK-4 Task over",
      ],
      ["@LK-1"],
    ]);
  });

  it("links a task by its short id where it has one, and by its long one where not", () => {
    const available = [availableTask("free", { shortId: "LK-2" }), availableTask("bare")];
    const { element } = board({ tasks: taskLists({ available }), agents: [] });
    expect([...element.querySelectorAll("a")].map((a) => a.getAttribute("href"))).toEqual([
      "/tasks/LK-2",
      "/tasks/bare",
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

  it("shows each task's links by name with a label in its tone, and counts those it leaves out", () => {
    const { element } = board({
      tasks: taskLists({
        held: [
          linked(
            heldTask("lark", ["lark-1"]),
            [
              { name: "#1", label: { text: "CI failing", tone: "danger" } },
              { name: "#2", label: { text: "ready", tone: "attention" } },
              { name: "code.example/3", label: null },
            ],
            2,
          ),
          linked(heldTask("gone", ["ended"]), [{ name: "gone", label: null }], 1),
        ],
        available: [linked(availableTask("free"), [{ name: "draft", label: null }])],
        finished: [
          linked(finishedTask("over"), [
            { name: "#4", label: { text: "merged", tone: "positive" } },
          ]),
        ],
      }),
      agents: [taskAgent("lark-1")],
    });
    const says = [...element.querySelectorAll(".task-row")].map((row) => [
      row.getAttribute("data-task"),
      [...row.querySelectorAll(".status-chip")].map((chip) => [
        chip.getAttribute("data-tone"),
        chip.textContent,
      ]),
      row.textContent?.match(/and \d+ more links?/)?.[0],
    ]);
    expect(says).toEqual([
      [
        "lark",
        [
          ["danger", "#1 · CI failing"],
          ["attention", "#2 · ready"],
          ["neutral", "code.example/3"],
        ],
        "and 2 more links",
      ],
      ["gone", [["neutral", "gone"]], "and 1 more link"],
      ["free", [["neutral", "draft"]], undefined],
      ["over", [["positive", "#4 · merged"]], undefined],
    ]);
  });

  it("moves by J and K among every task, once each", () => {
    const { element } = board(two);
    element.querySelector<HTMLElement>(".bz-scroll-pane")?.focus();
    expect(["j", "j", "j", "j", "j", "k"].map(press)).toEqual([
      "Task lark",
      "Task fern",
      "Task free",
      "Task over",
      "Task lark",
      "Task over",
    ]);
  });

  it("draws a subtask under its parent, whatever the agents on them are at, each counted", () => {
    const { element, texts } = board({
      tasks: taskLists({
        held: [
          { ...heldTask("early", ["lark-1"]), parentTaskId: "lead" },
          heldTask("alone", ["lark-1"]),
          { ...heldTask("lead", ["lark-1"]), shortId: "LK-7" },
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
    expect([texts(TITLE), under, texts(".task-section-count")[0]]).toEqual([
      ["Task alone", "Task lead", "Task early", "Task asks", "Task deep", "Task also"],
      [
        ["Subtasks of LK-7 Task lead", "Task lead"],
        ["Subtasks of Task asks", "Task asks"],
      ],
      "6",
    ]);
  });

  it("draws a subtask by itself while its parent isn't among the tasks drawn", () => {
    const { element, texts, pick } = board({
      agents: [taskAgent("lark-1"), taskAgent("fern-1")],
      tasks: taskLists({
        held: [
          { ...heldTask("lost", ["fern-1"]), project: "fern", parentTaskId: "gone" },
          heldTask("lark", ["lark-1"]),
          { ...heldTask("fern", ["fern-1"]), project: "fern", parentTaskId: "lark" },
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
      "In progress0An agent holds it",
      "Available0Ready tasks first",
      "Done, last 24 hours0",
    ]);
    expect(texts(NOTE)).toEqual([
      "No task is being worked on.",
      "No task is waiting to start.",
      "Nothing finished in the last 24 hours.",
    ]);
  });

  it("draws a count in its section's tone only where there is a task to count", () => {
    const { element } = board({ ...two, tasks: { ...two.tasks, finished: [] } });
    const counts = [...element.querySelectorAll<HTMLElement>(".task-section-count")];
    expect(counts.map((e) => e.dataset.tone)).toEqual(["accent", "neutral", "neutral"]);
  });

  it("says how many tasks a list cut short is of, never that it has none", () => {
    const { texts } = board({ ...two, tasks: { ...two.tasks, heldCount: 140 }, agents: [] });
    expect(texts(".task-section-count")).toEqual(["2+", "1", "1"]);
    expect(texts(NOTE)).toEqual(["Only the oldest 2 of 140 tasks an agent holds were read."]);
  });

  it("keeps focus on a task as it moves to another group, and in the pane once it has gone", () => {
    const { element, render } = board(two);
    element.querySelector<HTMLElement>('a[href="/tasks/lark"]')?.focus();
    const held = two.tasks.held.slice(1);
    const finished = [finishedTask("lark")];
    render({ ...two, tasks: taskLists({ held, available: two.tasks.available, finished }) });
    expect(document.activeElement?.textContent).toBe("Task lark");
    expect(press("k")).toBe("Task free");
    render({ ...two, tasks: taskLists({ finished: two.tasks.finished }) });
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
      "1 with no project is under All projects.",
      "1 with no project is under All projects.",
    ]);
  });

  it("starts in the project the app is at, though it has no task, until the person picks", () => {
    const { element, texts, pick, render } = board({ ...two, startsIn: "fern" });
    const at = () => [element.querySelector("label:has(:checked)")?.textContent, ...texts(TITLE)];
    expect(at()).toEqual(["fern", "Task fern"]);
    render({ ...two, startsIn: "moss" });
    expect(at()).toEqual(["moss"]);
    pick("lark");
    render({ ...two, startsIn: "fern" });
    expect(at()).toEqual(["lark", "Task lark"]);
  });

  it("folds the backlog under Available, and counts and draws it once asked for", () => {
    const tasks = taskLists({
      available: [availableTask("free")],
      putOff: [availableTask("later"), availableTask("someday", { project: "fern" })],
      putOffCount: 70,
    });
    const { element, texts, pick } = board({ tasks, agents: [], startsIn: "lark" });
    pick("All projects");
    const button = () => element.querySelector<HTMLElement>(".task-section button");
    const seen = () => [
      texts(TITLE),
      texts(".task-section-count")[1],
      button()?.textContent,
      button()?.getAttribute("aria-expanded"),
    ];
    const folded = [["Task free"], "1", "Show 2+ more in the backlog", "false"];
    expect([seen(), texts(NOTE).some((note) => note.includes("70"))]).toEqual([folded, false]);
    act(() => button()?.click());
    expect(seen()).toEqual([
      ["Task free", "Task later", "Task someday"],
      "3+",
      "Hide the backlog",
      "true",
    ]);
    expect(texts(NOTE)).toContain("Only the oldest 2 of 70 in the backlog were read.");
    pick("fern");
    expect(seen()).toEqual([["Task someday"], "1+", "Hide the backlog", "true"]);
    pick("All projects");
    act(() => button()?.click());
    expect(seen()).toEqual(folded);
  });

  it("says what of the backlog it can't place in the project, once that is asked for", () => {
    const tasks = taskLists({
      held: [heldTask("one", ["lark-1"])],
      putOff: [availableTask("none"), availableTask("someday", { project: "fern" })],
      putOffCount: 70,
    });
    const { element, texts, render } = board({ tasks, agents: [], startsIn: "lark" });
    const button = () => element.querySelector<HTMLElement>(".task-section button");
    const left = "1 with no project is under All projects.";
    const cut = "Only the oldest 2 of 70 in the backlog in all projects were read.";
    const told = () => [left, cut].map((note) => texts(NOTE).includes(note));
    expect([button()?.textContent, told()]).toEqual(["Show the backlog", [false, false]]);
    act(() => button()?.click());
    expect([button()?.textContent, told()]).toEqual(["Hide the backlog", [true, true]]);
    render({ tasks: { ...tasks, putOffCount: 2 }, agents: [], startsIn: "lark" });
    expect([button()?.textContent, told()]).toEqual(["Hide the backlog", [true, false]]);
    const others = tasks.putOff.slice(1);
    render({ tasks: { ...tasks, putOff: others }, agents: [], startsIn: "lark" });
    expect(button()?.textContent).toBe("Hide the backlog");
    render({ tasks: { ...tasks, putOff: [], putOffCount: 0 }, agents: [], startsIn: "lark" });
    expect(button()).toBeNull();
  });

  it("says a cut Available was read from its first tasks, as the ready ones come first", () => {
    const tasks = taskLists({ available: [availableTask("free")], availableCount: 90 });
    expect(board({ tasks, agents: [] }).texts(NOTE)).toContain("Only the first 1 of 90 were read.");
  });

  it("draws every project's tasks again once the picked one has none left", () => {
    const { texts, pick, render } = board(two);
    pick("fern");
    render({ ...two, tasks: { ...two.tasks, held: two.tasks.held.slice(0, 1) } });
    expect(texts(TITLE)).toEqual(["Task lark", "Task free", "Task over"]);
  });

  it("names each task's project only where the board has several", () => {
    const says = ".task-row-says";
    expect(board(two).texts(says).slice(0, 2)).toEqual(["lark", "fern"]);
    unmount();
    const lark = taskLists({ held: two.tasks.held.slice(0, 1) });
    expect(board({ ...two, tasks: lark }).texts(says)).toEqual([]);
  });
});
