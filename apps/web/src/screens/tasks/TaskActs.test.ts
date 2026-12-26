// @vitest-environment happy-dom
import { createElement } from "react";
import { afterEach, describe, expect, it } from "vitest";
import { wireId } from "../../subjects/subjects.fixture.ts";
import { NOW } from "../fleet/fleet.fixture.ts";
import { mounted } from "../needs-you/needs.fixture.ts";
import { type Acting, HELD, actingOn } from "./acts.fixture.ts";
import { useTaskCommands } from "./commands.ts";
import { button, choose, press, refusing, settle } from "./forms.fixture.ts";
import { TaskPage } from "./TaskPage.tsx";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const { mount, unmount } = mounted();
afterEach(unmount);

/** The page the menu is on, which has a say in where focus goes. */
const Page = ({ task, agents }: Acting) =>
  createElement(TaskPage, {
    task,
    size: "large",
    agents,
    now: NOW,
    commands: useTaskCommands(task),
  });
const open = actingOn(mount, Page);

const under = (n: number, shortId: string | null = null) => ({
  id: wireId("task", n),
  shortId,
  title: `Task ${n}`,
});
const named = () =>
  [...document.querySelectorAll("[role=alertdialog] li")].map((e) => e.textContent);

/** Asked until it is as expected, as a closed dialog gives focus back in a later frame. */
const focused = () => document.activeElement;
const OFTEN = { interval: 5 };

describe("TaskActs", () => {
  it("cancels the tasks under it only as the dialog has named them, or said how many more", async () => {
    const { posted } = await open({
      ...HELD,
      openBelow: [under(2, "LK-2"), under(3)],
      openBelowCount: 5,
    });
    await choose("Cancel task…");
    expect(named()).toEqual(["LK-2 Task 2", "Task 3", "and 3 more"]);
    expect(posted()).toEqual([]);
    await press("Cancel task and 5 open subtasks");
    expect(posted()).toEqual([["finish", { outcome: "cancelled", cascade: true }, "key-1"]]);
  });

  it("cancels as its dialog said when it opened, whatever comes under the task since", async () => {
    const { show, posted } = await open();
    await choose("Cancel task…");
    show({ ...HELD, openBelow: [under(2)] });
    expect(named()).toEqual([]);
    await press("Cancel task");
    expect(posted()).toEqual([["finish", { outcome: "cancelled" }, "key-1"]]);
  });

  it("leaves a cancel that named no subtask to be refused if one has come, with no try again", async () => {
    const { posted } = await open(
      HELD,
      refusing("/finish", ["conflict", "the task has open subtasks"]),
    );
    await choose("Cancel task…");
    await press("Cancel task");
    expect(posted()).toEqual([["finish", { outcome: "cancelled" }, "key-1"]]);
    expect(document.body.textContent).toContain("the task has open subtasks");
    expect(button("Try again")).toBeUndefined();
  });

  it("gives focus back to its menu once a dialog it opened has closed", async () => {
    const { show } = await open();
    await choose("Cancel task…");
    await press("Cancel");
    await expect.poll(focused, OFTEN).toBe(button("More"));
    await choose("Cancel task…");
    await press("Cancel task");
    show({ ...HELD, card: { title: "Sync", state: "cancelled" } });
    await expect.poll(focused, OFTEN).toBe(button("More"));
  });

  it("closes a dialog whose task has moved on under it", async () => {
    const { show } = await open();
    await choose("Cancel task…");
    show({ ...HELD, card: { title: "Sync", state: "done" } });
    await settle();
    expect(document.querySelector("[role=alertdialog]")).toBeNull();
    await expect.poll(focused, OFTEN).toBe(button("More"));
  });
});
