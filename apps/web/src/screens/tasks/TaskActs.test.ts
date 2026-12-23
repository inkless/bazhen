// @vitest-environment happy-dom
import { Fragment, createElement } from "react";
import { afterEach, describe, expect, it } from "vitest";
import { wireId } from "../../subjects/subjects.fixture.ts";
import { mounted } from "../needs-you/needs.fixture.ts";
import { type Acting, FREE, HELD, actingOn } from "./acts.fixture.ts";
import { useTaskCommands } from "./commands.ts";
import { button, field, fill, isOff, press, refusing, saidOf } from "./forms.fixture.ts";
import { AssignTask, FinishTask, WhyNotDone } from "./TaskActs.tsx";
import { holderRow } from "./tasks.fixture.ts";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const { mount, unmount } = mounted();
afterEach(unmount);

/** What ends the task, and what puts an agent on it. */
function Acts({ task, agents }: Acting) {
  const commands = useTaskCommands(task);
  return createElement(
    Fragment,
    null,
    createElement(FinishTask, { task, commands, whyNotDone: "why" }),
    createElement(WhyNotDone, { id: "why", task }),
    createElement(AssignTask, { agents, commands }),
  );
}
const open = actingOn(mount, Acts);

const off = (...labels: string[]) => labels.map(isOff);
const AGENT = wireId("agent", 2);
const under = (n: number) => ({ id: wireId("task", n), title: `Task ${n}` });
const options = (label: string) =>
  [...field(label).querySelectorAll("option")].map((o) => o.textContent);
const named = () =>
  [...document.querySelectorAll("[role=alertdialog] li")].map((e) => e.textContent);

/** What describes each field, in turn. */
const said = () => ["Agent", "Role"].map((label) => saidOf(field(label)));

describe("TaskActs", () => {
  it("marks a task done once every task under it has ended and it is confirmed, and says why not before", async () => {
    const { show, posted } = await open({ ...HELD, openBelow: [under(2)] });
    expect([off("Mark done\u2026"), saidOf(button("Mark done\u2026"))]).toEqual([
      [true],
      "Its open subtasks must finish before it can be marked done.",
    ]);
    show(HELD);
    await press("Mark done\u2026");
    expect(posted()).toEqual([]);
    await press("Mark done");
    expect(posted()).toEqual([["finish", { outcome: "done" }, "key-1"]]);
  });

  it("asks before it marks a task done, naming it, from a primary button", async () => {
    const { posted } = await open();
    expect(button("Mark done\u2026")?.className).toContain("button-primary");
    await press("Mark done\u2026");
    const dialog = document.querySelector("[role=alertdialog]");
    expect(dialog?.textContent).toContain("\u201cSync\u201d ends");
    expect(button("Mark done")?.className).toContain("button-primary");
    expect(posted()).toEqual([]);
  });

  it("describes each field of the assignment by why it was refused, until one changes", async () => {
    await open(FREE, refusing("/assign", ["conflict", "already on the task"]));
    expect(said()).toEqual([undefined, undefined]);
    fill("Agent", AGENT);
    await press("Assign");
    expect(said()).toEqual(["already on the task", "already on the task"]);
    fill("Role", "lead");
    expect(said()).toEqual([undefined, undefined]);
  });

  it("cancels the tasks under it only as the dialog has named them, or said how many more", async () => {
    const { posted } = await open({ ...HELD, openBelow: [under(2), under(3)], openBelowCount: 5 });
    await press("Cancel task\u2026");
    expect(named()).toEqual(["Task 2", "Task 3", "and 3 more"]);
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

  it("gives it to the agent picked, by name, as a worker unless another role is, then picks no one", async () => {
    const { show, posted } = await open(FREE);
    expect([options("Agent"), options("Role")]).toEqual([
      ["Choose an agent", "lark-1", "lark-2"],
      ["Lead", "Worker"],
    ]);
    expect(off("Assign")).toEqual([true]);
    fill("Agent", AGENT);
    await press("Assign");
    expect(posted()).toEqual([["assign", { agentId: AGENT, role: "worker" }, "key-1"]]);
    show({ ...FREE, holders: [holderRow(2)] });
    expect(field("Agent").value).toBe("");
  });

  it("gives it to no one in place of an agent that ended once picked", async () => {
    const { fleet } = await open(FREE);
    fill("Agent", AGENT);
    expect(off("Assign")).toEqual([false]);
    fleet(1);
    expect([options("Agent"), field("Agent").value, off("Assign")]).toEqual([
      ["Choose an agent", "lark-1"],
      "",
      [true],
    ]);
  });
});
