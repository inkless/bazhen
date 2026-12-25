// @vitest-environment happy-dom
import { createElement } from "react";
import { afterEach, describe, expect, it } from "vitest";
import { wireId } from "../../subjects/subjects.fixture.ts";
import { mounted } from "../needs-you/needs.fixture.ts";
import { type Acting, HELD, actingOn } from "./acts.fixture.ts";
import { useTaskCommands } from "./commands.ts";
import { button, press, refusing } from "./forms.fixture.ts";
import { CancelTask } from "./TaskActs.tsx";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const { mount, unmount } = mounted();
afterEach(unmount);

const Acts = ({ task }: Acting) =>
  createElement(CancelTask, { task, commands: useTaskCommands(task) });
const open = actingOn(mount, Acts);

const under = (n: number, shortId: string | null = null) => ({
  id: wireId("task", n),
  shortId,
  title: `Task ${n}`,
});
const named = () =>
  [...document.querySelectorAll("[role=alertdialog] li")].map((e) => e.textContent);

describe("CancelTask", () => {
  it("cancels the tasks under it only as the dialog has named them, or said how many more", async () => {
    const { posted } = await open({
      ...HELD,
      openBelow: [under(2, "LK-2"), under(3)],
      openBelowCount: 5,
    });
    await press("Cancel task\u2026");
    expect(named()).toEqual(["LK-2 Task 2", "Task 3", "and 3 more"]);
    expect(posted()).toEqual([]);
    await press("Cancel task and 5 open subtasks");
    expect(posted()).toEqual([["finish", { outcome: "cancelled", cascade: true }, "key-1"]]);
  });

  it("cancels as its dialog said when it opened, whatever comes under the task since", async () => {
    const { show, posted } = await open();
    await press("Cancel task\u2026");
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
    await press("Cancel task\u2026");
    await press("Cancel task");
    expect(posted()).toEqual([["finish", { outcome: "cancelled" }, "key-1"]]);
    expect(document.body.textContent).toContain("the task has open subtasks");
    expect(button("Try again")).toBeUndefined();
  });
});
