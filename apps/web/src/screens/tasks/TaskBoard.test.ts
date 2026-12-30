// @vitest-environment happy-dom
import { act, createElement } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { NOW } from "../fleet/fleet.fixture.ts";
import { aProject, noProject } from "../../shell/projects.fixture.ts";
import { fakeSight } from "../list/list-end.fixture.ts";
import { readLists, type Stood } from "./board.fixture.ts";
import { useBoardChoices } from "./choices.tsx";
import { TaskBoard, type TaskBoardProps } from "./TaskBoard.tsx";
import {
  availableTask,
  finishedTask,
  heldTask,
  linkChip,
  linked,
  taskAgent,
} from "./tasks.fixture.ts";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const PROJECTS = [aProject("lark"), noProject(), aProject("moss"), aProject("fern")];

beforeEach(() => void fakeSight());
let unmount = () => {};
afterEach(() => {
  unmount();
  vi.unstubAllGlobals();
});

type Drawn = Pick<TaskBoardProps, "agents" | "projects" | "project"> & {
  tasks?: Stood;
  /** Every task is drawn, not what goes on now. */
  isAll?: boolean;
};

const Board = ({ tasks = {}, isAll = false, ...props }: Drawn) =>
  createElement(TaskBoard, {
    projects: PROJECTS,
    ...props,
    choices: useBoardChoices(),
    lists: { read: readLists(tasks, isAll), readMore: () => {} },
    now: NOW,
  });

function board(props: Drawn) {
  const element = document.createElement("div");
  document.body.append(element);
  const root = createRoot(element);
  const render = (next: Drawn) => act(() => root.render(createElement(Board, next)));
  render(props);
  unmount = () => {
    act(() => root.unmount());
    element.remove();
  };
  const texts = (selector: string) =>
    [...element.querySelectorAll(selector)].map((e) => e.textContent ?? "");
  return { element, render, texts };
}

const two = {
  isAll: true,
  tasks: {
    held: [heldTask("lark", ["lark-1"]), { ...heldTask("fern", ["fern-1"]), project: "fern" }],
    available: [availableTask("free")],
    finished: [finishedTask("over", { outcome: "cancelled" })],
  },
  agents: [taskAgent("lark-1"), taskAgent("fern-1")],
};

/** Presses `key` where focus is, giving the text of what holds focus after. */
function press(key: string) {
  const event = new KeyboardEvent("keydown", { key, bubbles: true, cancelable: true });
  act(() => void document.activeElement?.dispatchEvent(event));
  return document.activeElement?.textContent;
}

/** `row` as a subtask of the task `id`, whose short id is `shortId`. */
const partOf = <T extends object>(id: string, shortId: string | null, row: T) => ({
  ...row,
  parentTaskId: id,
  parentShortId: shortId,
});

const TITLE = ".task-row-title";
const NOTE = ".list-page-body > p";

const HEAD = ".list-section-head";

const done = (count: number) => Array.from({ length: count }, (_, n) => finishedTask(`d${n}`));

describe("TaskBoard", () => {
  it("links every held task to the task itself, by its title and its agent", () => {
    const { element } = board({ ...two, tasks: { held: two.tasks.held } });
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
      isAll: true,
      tasks: {
        held: [{ ...heldTask("held", ["LK-1"]), shortId: "LK-1" }],
        available: [availableTask("free", { shortId: "LK-2" }), availableTask("bare")],
        putOff: [availableTask("put", { shortId: "LK-3" })],
        finished: [finishedTask("over", { shortId: "LK-4" })],
      },
      agents: [taskAgent("LK-1")],
    });
    expect([
      texts(".task-row-id"),
      [...element.querySelectorAll(TITLE)].map((a) => a.getAttribute("aria-label")),
      texts(".task-row-who"),
    ]).toEqual([
      ["LK-1", "LK-2", "LK-4", "LK-3"],
      [
        "LK-1 Task held, agent LK-1",
        "LK-2 Task free",
        "Task bare",
        "LK-4 Task over",
        "LK-3 Task put",
      ],
      ["@LK-1"],
    ]);
  });

  it("links a task by its short id where it has one, and by its long one where not", () => {
    const available = [availableTask("free", { shortId: "LK-2" }), availableTask("bare")];
    const { element } = board({ tasks: { available }, agents: [] });
    expect([...element.querySelectorAll("a")].map((a) => a.getAttribute("href"))).toEqual([
      "/tasks/LK-2",
      "/tasks/bare",
    ]);
  });

  it("links a task no listed agent holds to the task itself", () => {
    const { element } = board({
      tasks: {
        held: [heldTask("gone", ["ended"])],
        available: [availableTask("free")],
        finished: [finishedTask("over")],
      },
      agents: [],
    });
    expect([...element.querySelectorAll("a")].map((a) => a.getAttribute("href"))).toEqual([
      "/tasks/gone",
      "/tasks/free",
      "/tasks/over",
    ]);
  });

  it("shows each task's links by name with their labels, and counts the links and labels it leaves out", () => {
    const { element } = board({
      tasks: {
        held: [
          linked(
            heldTask("lark", ["lark-1"]),
            [
              linkChip(
                "#1",
                [
                  { text: "CI failing", tone: "danger" },
                  { text: "draft", tone: "neutral" },
                  { text: "p1", tone: "caution" },
                ],
                2,
              ),
              linkChip("#2", [{ text: "ready", tone: "attention" }]),
              linkChip("code.example/3"),
            ],
            2,
          ),
          linked(heldTask("gone", ["ended"]), [linkChip("gone")], 1),
        ],
        available: [linked(availableTask("free"), [linkChip("draft")])],
        finished: [
          linked(finishedTask("over"), [linkChip("#4", [{ text: "merged", tone: "positive" }])]),
        ],
      },
      agents: [taskAgent("lark-1")],
    });
    const says = [...element.querySelectorAll(".task-row")].map((row) => [
      row.getAttribute("data-task"),
      [...row.querySelectorAll(".task-row-link")].map((link) => [
        link.querySelector(".task-row-link-name")?.textContent,
        ...[...link.querySelectorAll(".status-chip")].map(
          (chip) => `${chip.textContent} ${chip.getAttribute("data-tone")}`,
        ),
        link.querySelector(".task-row-more:not([data-phone])")?.textContent,
        link.querySelector(".task-row-more[data-phone]")?.textContent,
      ]),
      row.textContent?.match(/and \d+ more links?/)?.[0],
    ]);
    expect(says).toEqual([
      [
        "lark",
        [
          ["#1", "CI failing danger", "draft neutral", "p1 caution", "+2", "+4"],
          ["#2", "ready attention", undefined, undefined],
          [undefined, "code.example/3 neutral", undefined, undefined],
        ],
        "and 2 more links",
      ],
      ["gone", [[undefined, "gone neutral", undefined, undefined]], "and 1 more link"],
      ["free", [[undefined, "draft neutral", undefined, undefined]], undefined],
      ["over", [["#4", "merged positive", undefined, undefined]], undefined],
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
      tasks: {
        held: [
          { ...heldTask("early", ["lark-1"]), parentTaskId: "lead" },
          heldTask("alone", ["lark-1"]),
          { ...heldTask("lead", ["lark-1"]), shortId: "LK-7" },
          { ...heldTask("asks", ["fern-1"]), parentTaskId: "lead" },
          { ...heldTask("deep", ["lark-1"]), parentTaskId: "asks" },
          { ...heldTask("also", ["fern-1"]), parentTaskId: "asks" },
        ],
      },
      agents: two.agents,
    });
    const under = [...element.querySelectorAll("ul ul")].map((list) => [
      list.getAttribute("aria-label"),
      list.closest("li")?.querySelector(TITLE)?.textContent,
    ]);
    expect([texts(TITLE), under, texts(".list-section-count")[0]]).toEqual([
      ["Task alone", "Task lead", "Task early", "Task asks", "Task deep", "Task also"],
      [
        ["Subtasks of LK-7 Task lead", "Task lead"],
        ["Subtasks of Task asks", "Task asks"],
      ],
      "6",
    ]);
  });

  it("draws a subtask by itself while its parent isn't among the tasks drawn", () => {
    const lost = { ...heldTask("lost", ["fern-1"]), parentTaskId: "gone" };
    const under = { ...heldTask("fern", ["fern-1"]), parentTaskId: "lark" };
    const { element, texts, render } = board({
      tasks: { held: [lost, heldTask("lark", ["lark-1"]), under] },
    });
    const all = [texts(TITLE), element.querySelectorAll("ul ul").length];
    render({ tasks: { held: [lost, under] } });
    expect([all, [texts(TITLE), element.querySelectorAll("ul ul").length]]).toEqual([
      [["Task lost", "Task lark", "Task fern"], 1],
      [["Task lost", "Task fern"], 0],
    ]);
  });

  it("tells a screen reader what a subtask is part of, after who is on it", () => {
    const { element } = board({
      tasks: {
        held: [
          { ...heldTask("lead", ["lark-1"]), shortId: "LK-7" },
          partOf("lead", "LK-7", heldTask("asks", ["fern-1"])),
          partOf("asks", null, heldTask("deep", ["fern-1"])),
          partOf("gone", "LK-3", heldTask("lost", ["fern-1"])),
          partOf("gone", null, heldTask("nameless", ["fern-1"])),
        ],
      },
      agents: two.agents,
    });
    const said = [...element.querySelectorAll(TITLE)].map((link) =>
      link.getAttribute("aria-label"),
    );
    expect(said).toEqual([
      "LK-7 Task lead, agent lark-1",
      "Task asks, agent fern-1, part of LK-7",
      "Task deep, agent fern-1, part of Task asks",
      "Task lost, agent fern-1, part of LK-3",
      "Task nameless, agent fern-1, part of another task",
    ]);
  });

  it("says in words what a subtask is part of where no line leads to it from its parent", () => {
    const chain = [2, 3, 4, 5, 6].map((n) =>
      partOf(`${n - 1}`, `LK-${n - 1}`, { ...heldTask(`${n}`, ["fern-1"]), shortId: `LK-${n}` }),
    );
    const { element, texts } = board({
      tasks: {
        held: [
          { ...heldTask("1", ["lark-1"]), shortId: "LK-1" },
          ...chain,
          partOf("gone", "LK-90", heldTask("lost", ["fern-1"])),
        ],
      },
      agents: two.agents,
      project: "lark",
    });
    const lined = [...element.querySelectorAll("ul ul")].map((l) => l.getAttribute("data-lined"));
    expect([texts(".task-row-under"), lined]).toEqual([
      [
        "@lark-1",
        "@fern-1",
        "@fern-1",
        "@fern-1",
        "@fern-1Part of LK-4",
        "@fern-1Part of LK-5",
        "@fern-1Part of LK-90",
      ],
      ["true", "true", "true", "false", "false"],
    ]);
  });

  it("says in words what a task nobody works on is part of, even under its parent", () => {
    const under = { parentTaskId: "free", parentShortId: "LK-1" };
    const { element, texts } = board({
      isAll: true,
      tasks: {
        available: [
          availableTask("free", { shortId: "LK-1" }),
          availableTask("next", under),
          availableTask("nameless", { parentTaskId: "next" }),
        ],
        putOff: [availableTask("later", under)],
        finished: [
          finishedTask("over", under),
          finishedTask("not", { ...under, outcome: "cancelled" }),
        ],
      },
      project: "lark",
    });
    const labels = [...element.querySelectorAll(TITLE)].map((a) => a.getAttribute("aria-label"));
    expect([texts(".task-row-under"), labels, element.querySelectorAll("ul ul").length]).toEqual([
      [
        "ready to start",
        "Part of LK-1 · ready to start",
        "Part of Task next · ready to start",
        "Part of LK-1 · done 2h ago",
        "Part of LK-1",
        "Part of LK-1 · cancelled 2h ago",
      ],
      [
        "LK-1 Task free",
        "Task next, part of LK-1",
        "Task nameless, part of Task next",
        "Task over, part of LK-1",
        "Task later, part of LK-1",
        "Task not, part of LK-1",
      ],
      0,
    ]);
  });

  it("keeps focus on a task as it moves to another group, and in the pane once it has gone", () => {
    const { element, render } = board(two);
    element.querySelector<HTMLElement>('a[href="/tasks/lark"]')?.focus();
    const held = two.tasks.held.slice(1);
    const finished = [finishedTask("lark")];
    render({ ...two, tasks: { held, available: two.tasks.available, finished } });
    expect(document.activeElement?.textContent).toBe("Task lark");
    expect(press("k")).toBe("Task free");
    render({ ...two, tasks: { finished: two.tasks.finished } });
    expect(document.activeElement).toBe(element.querySelector(".bz-scroll-pane"));
  });

  it("says how and when a finished task ended, in place of its age", () => {
    const finished = [finishedTask("a"), finishedTask("b", { outcome: "cancelled" })];
    const { texts } = board({ isAll: true, tasks: { finished } });
    expect([texts(".task-row-says"), texts(".task-row-age")]).toEqual([
      ["done 2h ago", "cancelled 2h ago"],
      [],
    ]);
  });

  it("names each task's project only where it draws several projects' tasks", () => {
    const said = [{}, { project: "proj-lark" }, { projects: PROJECTS.slice(0, 1) }].map((over) => {
      const seen = board({ ...two, ...over }).texts(".task-row-says");
      unmount();
      return seen.slice(0, 2);
    });
    expect(said).toEqual([
      ["lark", "fern"],
      ["ready to start", "cancelled 2h ago"],
      ["ready to start", "cancelled 2h ago"],
    ]);
  });

  it("opens with what goes on now and the five done last, and says how many there are", () => {
    const tasks: Stood = {
      held: two.tasks.held,
      available: [availableTask("free")],
      putOff: [availableTask("later")],
      finished: [...done(1200), finishedTask("over", { outcome: "cancelled" })],
    };
    const { element, texts } = board({ tasks });
    const lately = [...element.querySelectorAll(".list-section")].at(-1);
    expect([
      texts(HEAD),
      lately?.querySelectorAll(TITLE).length,
      texts(".list-page-body > p"),
    ]).toEqual([["In progress2", "Available1", "Done lately1,200"], 5, ["All 1,205 tasks"]]);
  });

  it("draws every state's tasks as all are asked for, each counted in its tone", () => {
    const { element, texts } = board({
      isAll: true,
      tasks: {
        ...two.tasks,
        putOff: [availableTask("later")],
        finished: [...done(7), ...two.tasks.finished],
      },
    });
    const counts = [...element.querySelectorAll<HTMLElement>(".list-section-count")];
    expect([texts(HEAD), counts.map((e) => e.dataset.tone), texts(NOTE)]).toEqual([
      ["In progress2", "Available1", "Done7", "Put off1", "Cancelled1"],
      ["accent", "neutral", "positive", "neutral", "neutral"],
      [],
    ]);
  });

  it("offers no more tasks than it draws where those are all", () => {
    const tasks = { available: [availableTask("free")], finished: done(2) };
    const { element, texts } = board({ tasks });
    expect([element.querySelectorAll(TITLE).length, texts(NOTE)]).toEqual([3, []]);
  });

  it("says so where no task fits, and not where the only ones are put off", () => {
    const seen = [board({ tasks: {} }).texts(NOTE)];
    unmount();
    seen.push(board({ tasks: { putOff: [availableTask("later")] } }).texts(NOTE));
    expect(seen).toEqual([["No task fits that."], ["All 1 task"]]);
  });
});
