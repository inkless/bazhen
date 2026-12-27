// @vitest-environment happy-dom
import { act, createElement } from "react";
import { afterEach, describe, expect, it } from "vitest";
import { wireId } from "../../subjects/subjects.fixture.ts";
import { NOW, fleetBody, wireAgent } from "../fleet/fleet.fixture.ts";
import { mounted } from "../needs-you/needs.fixture.ts";
import { acts, taken } from "./forms.fixture.ts";
import { TaskScreen } from "./TaskScreen.tsx";
import { holderRow, pastRow, taskBody, readTask } from "./tasks.fixture.ts";

const { mount, unmount } = mounted();
afterEach(() => {
  unmount();
  window.history.replaceState(null, "", "/");
});

const ID = wireId("task", 1);
const TASK = taskBody(readTask({ card: { title: "Sync" }, holders: [holderRow(1)] }));
const FLEET = fleetBody([wireAgent(1)]);

function screen(id = ID, at?: "files") {
  const page = mount(taken);
  page.render(createElement(TaskScreen, { id, at, size: "large", now: NOW }));
  const subOf = (view: string) => {
    const open = page.fake.sent.find((sent) => sent.type === "open" && sent.view === view);
    if (open?.type !== "open") throw new Error(`${view} wasn't opened`);
    return open.sub;
  };
  const texts = (selector: string) =>
    [...page.element.querySelectorAll(selector)].map((e) => e.textContent);
  return {
    ...page,
    task: subOf("work.task"),
    fleet: subOf("agents"),
    drawn: () => [texts("h1"), texts(".task-rows a"), texts("[role=alert]")],
    texts,
  };
}

const TOO_LARGE = "this view is too large for the daemon to send";

describe("TaskScreen", () => {
  it("draws nothing of the task until the agents on it can be named", () => {
    const { fake, task, fleet, drawn } = screen();
    act(() => fake.view(task, TASK));
    expect(drawn()).toEqual([[], [], []]);
    act(() => fake.view(fleet, FLEET));
    expect(drawn()).toEqual([["Sync"], ["@lark-1"], []]);
  });

  it("goes from the long id in an old address to the short one, with no step back to it", () => {
    const card = { title: "Sync", shortId: "LK-214" };
    window.history.replaceState(null, "", `/tasks/${ID}`);
    const steps = window.history.length;
    const { fake, task, fleet, drawn } = screen();
    act(() => fake.view(fleet, FLEET));
    act(() => fake.view(task, taskBody(readTask({ card }))));
    expect([window.location.pathname, window.history.length - steps, drawn()[0]]).toEqual([
      "/tasks/LK-214",
      0,
      [],
    ]);
  });

  it("stays at the task's files as the address takes the short id", () => {
    window.history.replaceState(null, "", `/tasks/${ID}/files`);
    const { fake, task } = screen(ID, "files");
    act(() => fake.view(task, taskBody(readTask({ card: { title: "Sync", shortId: "LK-214" } }))));
    expect(window.location.pathname).toBe("/tasks/LK-214/files");
  });

  it("draws the task at the address of its short id", () => {
    const { fake, task, fleet, drawn } = screen("LK-214");
    act(() => fake.view(fleet, FLEET));
    act(() => fake.view(task, taskBody(readTask({ card: { title: "Sync", shortId: "LK-214" } }))));
    expect(drawn()[0]).toEqual(["LK-214 Sync"]);
  });

  it.each(["not_found", "bad_args"] as const)(
    "leads from an address of no task to the Tasks screen, fleet or no fleet: %s",
    (reason) => {
      const { fake, task, texts, element } = screen();
      act(() => fake.gone(task, reason));
      expect([
        texts(".empty-state-title"),
        element.querySelector("a")?.getAttribute("href"),
      ]).toEqual([["There's no such task."], "/tasks"]);
    },
  );

  it("still draws the task when the fleet can't be had, and says so", () => {
    const { fake, task, fleet, drawn } = screen();
    act(() => fake.view(task, TASK));
    act(() => fake.gone(fleet, "too_large"));
    expect(drawn()).toEqual([["Sync"], ["An agent"], [`Couldn't read the fleet: ${TOO_LARGE}`]]);
  });

  it("keeps the task it had read when a later read fails, and says so", () => {
    const { fake, task, fleet, drawn } = screen();
    act(() => fake.view(fleet, FLEET));
    act(() => fake.view(task, TASK));
    act(() => fake.gone(task, "too_large"));
    expect(drawn()).toEqual([["Sync"], ["@lark-1"], [`Couldn't read the task: ${TOO_LARGE}`]]);
  });

  it("offers what can be done to an open task or an ended one only while it can be read", async () => {
    const { fake, task, fleet } = screen();
    act(() => fake.view(fleet, FLEET));
    act(() => fake.view(task, TASK));
    expect(await acts()).toEqual([["Cancel task…", false]]);
    act(() => fake.gone(task, "too_large"));
    expect(await acts()).toBeUndefined();
    act(() =>
      fake.view(
        task,
        taskBody(readTask({ card: { state: "done" }, past: [pastRow(1, "task_finished")] })),
        2,
      ),
    );
    expect(await acts()).toEqual([["Open again", false]]);
  });

  it("says it can't read a task of a shape this build doesn't know", () => {
    const { fake, task, fleet, drawn } = screen();
    act(() => fake.view(fleet, FLEET));
    act(() => fake.view(task, { ...TASK, lists: { ...TASK.lists, task: [{ id: ID }] } }));
    expect(drawn()).toEqual([[], [], ["This page can't read what the daemon says of this task."]]);
  });
});
