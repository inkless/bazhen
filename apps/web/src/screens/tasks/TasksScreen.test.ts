// @vitest-environment happy-dom
import { act, createElement } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, describe, expect, it } from "vitest";
import { fakeSubjects, wireId } from "../../subjects/subjects.fixture.ts";
import { NOW } from "../fleet/fleet.fixture.ts";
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

/** The screen over a fake client; `subOf` is the subscription it reads a view by. */
function screen() {
  const fake = fakeSubjects();
  const element = document.createElement("div");
  document.body.append(element);
  const root = createRoot(element);
  act(() =>
    root.render(createElement(fake.Provide, null, createElement(TasksScreen, { now: NOW }))),
  );
  unmount = () => {
    act(() => root.unmount());
    element.remove();
  };
  const subOf = (view: string) => {
    const open = fake.sent.find((sent) => sent.type === "open" && sent.view === view);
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
  return { fake, subOf, drawn, errors, notes };
}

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
