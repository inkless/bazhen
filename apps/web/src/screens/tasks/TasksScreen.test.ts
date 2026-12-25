// @vitest-environment happy-dom
import { act, createElement, type ReactNode } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, describe, expect, it } from "vitest";
import { fakeHost } from "../../host/host.fixture.ts";
import { HostContext } from "../../host/hooks.ts";
import { fakeSubjects, wireId } from "../../subjects/subjects.fixture.ts";
import { ProjectsProvider } from "../../shell/project.tsx";
import { NOW } from "../fleet/fleet.fixture.ts";
import { BoardChoicesProvider } from "./choices.tsx";
import { TasksScreen } from "./TasksScreen.tsx";
import { availableTask, heldTask, taskAgent } from "./tasks.fixture.ts";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

let unmount = () => {};
afterEach(() => unmount());

const LARK = wireId("agent", 1);
const TASKS = {
  fields: { heldCount: 1, availableCount: 1, putOffCount: 0, finishedCount: 0 },
  lists: {
    held: [{ ...heldTask(wireId("task", 1), [LARK]), title: "Sync" }],
    available: [{ ...availableTask(wireId("task", 2)), title: "Import" }],
    putOff: [],
    finished: [],
  },
};
const AGENT = {
  ...taskAgent(LARK, { name: "lark-1", needsYou: true }),
  label: "lark-1",
  project: "lark",
  harness: "claude-code",
  shells: { total: 0, busy: 0 },
  startOverdueAt: null,
  startPhase: null,
  contextUsedPercent: null,
  labels: { role: "worker" },
};
const FLEET = {
  fields: { liveCount: 1, endedCount: 0 },
  lists: { groups: [], agents: [AGENT], ended: [] },
};

const TOO_LARGE = "this view is too large for the daemon to send";
const FLEET_FAILED = `Can't read the fleet: ${TOO_LARGE}`;
const TASKS_FAILED = "Can't read the tasks: this daemon has no such view; it may be another build";

const SCREEN = createElement(TasksScreen, { now: NOW });

/** The screen over a fake client; `subOf` is the subscription it reads a view by. */
function screen() {
  const fake = fakeSubjects();
  const element = document.createElement("div");
  document.body.append(element);
  const root = createRoot(element);
  const { host } = fakeHost();
  /** Draws the screen, or a page with none in its place. */
  const draw = (centre: ReactNode) => {
    const kept = createElement(BoardChoicesProvider, null, centre);
    const projects = createElement(ProjectsProvider, null, kept);
    const page = createElement(HostContext, { value: host }, projects);
    act(() => root.render(createElement(fake.Provide, null, page)));
  };
  draw(SCREEN);
  unmount = () => {
    act(() => root.unmount());
    element.remove();
  };
  const subOf = (view: string) => {
    const open = fake.sent.findLast((sent) => sent.type === "open" && sent.view === view);
    if (open?.type !== "open") throw new Error(`${view} wasn't opened`);
    return open.sub;
  };
  /** Each section drawn, by its heading, with its tasks' titles. */
  const drawn = () =>
    [...element.querySelectorAll(".task-section")].map((section) => [
      section.querySelector("h2")?.textContent,
      ...[...section.querySelectorAll(".task-row-title")].map((e) => e.textContent),
    ]);
  const errors = () => [...element.querySelectorAll("[role=alert]")].map((e) => e.textContent);
  const notes = () => [...element.querySelectorAll(".task-section > p")].map((e) => e.textContent);
  return { element, fake, draw, subOf, drawn, errors, notes };
}

/** The titles the screen opens with while its one agent, and so the rail, is in `project`. */
const startIn = (project: string) => {
  const { fake, subOf, drawn } = screen();
  const fern = { ...availableTask(wireId("task", 2)), title: "Import", project: "fern" };
  const groups = [{ id: "one", environmentId: wireId("env", 1), project, agentIds: [LARK] }];
  act(() =>
    fake.view(subOf("work.tasks"), {
      ...TASKS,
      lists: { ...TASKS.lists, available: [fern] },
    }),
  );
  act(() => fake.view(subOf("agents"), { ...FLEET, lists: { ...FLEET.lists, groups } }));
  const titles = drawn().flatMap(([, ...tasks]) => tasks);
  unmount();
  return titles;
};

describe("TasksScreen", () => {
  it("draws no task until it has both the tasks and the fleet, then each where it stands", () => {
    const { fake, subOf, drawn, errors } = screen();
    act(() => fake.view(subOf("work.tasks"), TASKS));
    expect(drawn()).toEqual([]);
    act(() => fake.view(subOf("agents"), FLEET));
    expect([drawn(), errors()]).toEqual([
      [["Needs you", "Sync"], ["In progress"], ["Available", "Import"], ["Done, last 24 hours"]],
      [],
    ]);
  });

  it("starts in the rail's project, and in all of them where the rail's agents are in none", () => {
    expect([startIn("lark"), startIn("fern"), startIn("")]).toEqual([
      ["Sync"],
      ["Import"],
      ["Sync", "Import"],
    ]);
  });

  it("keeps the project picked and the backlog shown while a task's page takes its place", () => {
    const { element, fake, draw, subOf } = screen();
    const later = availableTask(wireId("task", 3), { title: "Later", project: "fern" });
    const send = () =>
      act(() => {
        fake.view(subOf("work.tasks"), {
          fields: { ...TASKS.fields, putOffCount: 1 },
          lists: { ...TASKS.lists, putOff: [later] },
        });
        fake.view(subOf("agents"), FLEET);
      });
    const backlog = () => element.querySelector<HTMLElement>(".task-section button");
    const seen = () => [
      element.querySelector("label:has(:checked)")?.textContent,
      backlog()?.textContent,
    ];
    send();
    const labels = [...element.querySelectorAll("label")];
    act(() => labels.find((label) => label.textContent === "fern")?.click());
    act(() => backlog()?.click());
    expect(seen()).toEqual(["fern", "Hide the backlog"]);
    draw(null);
    expect(element.querySelector(".task-board")).toBeNull();
    draw(SCREEN);
    send();
    expect(seen()).toEqual(["fern", "Hide the backlog"]);
  });

  it("still draws the tasks when the fleet can't be had, and says so", () => {
    const { fake, subOf, drawn, errors } = screen();
    act(() => fake.view(subOf("work.tasks"), TASKS));
    act(() => fake.gone(subOf("agents"), "too_large"));
    expect(drawn()).toEqual([
      ["Needs you"],
      ["In progress", "Sync"],
      ["Available", "Import"],
      ["Done, last 24 hours"],
    ]);
    expect(errors()).toEqual([FLEET_FAILED]);
  });

  it("says why there are no tasks when they can't be had, and claims nothing of any section", () => {
    const { fake, subOf, drawn, errors } = screen();
    act(() => fake.view(subOf("agents"), FLEET));
    act(() => fake.gone(subOf("work.tasks"), "unknown_view"));
    expect([drawn(), errors()]).toEqual([[], [TASKS_FAILED]]);
  });

  it("says of each that failed which it is, when neither can be had", () => {
    const { fake, subOf, errors } = screen();
    act(() => fake.gone(subOf("work.tasks"), "too_large"));
    act(() => fake.gone(subOf("agents"), "too_large"));
    expect(errors()).toEqual([`Can't read the tasks: ${TOO_LARGE}`, FLEET_FAILED]);
  });

  it("doesn't say that no task waits on you once the fleet it had read fails", () => {
    const { fake, subOf, notes } = screen();
    const calm = { ...AGENT, needsYou: false };
    act(() => fake.view(subOf("work.tasks"), TASKS));
    act(() => fake.view(subOf("agents"), { ...FLEET, lists: { ...FLEET.lists, agents: [calm] } }));
    const before = notes()[0];
    act(() => fake.gone(subOf("agents"), "too_large"));
    expect([before, notes()[0]]).toEqual([
      "No task waits on you.",
      "Not every task could be checked.",
    ]);
  });

  it("keeps the tasks where it last put them once the fleet it had read fails, and says so", () => {
    const { fake, subOf, drawn, errors } = screen();
    act(() => fake.view(subOf("work.tasks"), TASKS));
    act(() => fake.view(subOf("agents"), FLEET));
    act(() => fake.gone(subOf("agents"), "too_large"));
    expect([drawn()[0], errors()]).toEqual([["Needs you", "Sync"], [FLEET_FAILED]]);
  });
});
