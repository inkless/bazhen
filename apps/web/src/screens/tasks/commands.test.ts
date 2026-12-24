// @vitest-environment happy-dom
import { act, createElement } from "react";
import { afterEach, describe, expect, it } from "vitest";
import { wireId } from "../../subjects/subjects.fixture.ts";
import { NOW } from "../fleet/fleet.fixture.ts";
import { mounted } from "../needs-you/needs.fixture.ts";
import { type Acting, FREE, HELD, actingOn } from "./acts.fixture.ts";
import { useTaskCommands } from "./commands.ts";
import { button, field, fill, isOff, press, refusing, saidOf } from "./forms.fixture.ts";
import { TaskPage } from "./TaskPage.tsx";
import { pastRow } from "./tasks.fixture.ts";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const { mount, unmount } = mounted();
afterEach(unmount);

/** The task's page, with what can be done to it. */
const Page = ({ task, agents }: Acting) =>
  createElement(TaskPage, { task, agents, now: NOW, commands: useTaskCommands(task) });
const open = actingOn(mount, Page);

const off = (...labels: string[]) => labels.map(isOff);
const AGENT = wireId("agent", 2);
const CHANGE = "What should change?";
/** "Sync", which agent 1 left, and agent 2 was on to the end. */
const ENDED = {
  card: { title: "Sync", state: "done" as const },
  past: [pastRow(2, "task_finished"), pastRow(1, "unassigned")],
};
const alerts = () => [...document.querySelectorAll(".task-problem")].map((e) => e.textContent);

describe("useTaskCommands", () => {
  it("lets nothing else be asked until the page shows an agent was taken off", async () => {
    const { show, posted } = await open();
    await press("Unassign lark-1");
    expect(posted()).toEqual([["unassign", { assignmentId: wireId("asgn", 1) }, "key-1"]]);
    expect(off("Mark done\u2026", "Cancel task\u2026")).toEqual([true, true]);
    show(FREE);
    expect(off("Mark done\u2026", "Cancel task\u2026")).toEqual([false, false]);
  });

  it("tries one with no answer again under its key, and waits for nothing the page showed before", async () => {
    const page = await open(HELD, refusing("/unassign", [null, "no answer"]));
    await press("Unassign lark-1");
    expect(document.body.textContent).toContain("Couldn't take lark-1 off Sync.");
    page.show(FREE);
    await press("Try again");
    expect(page.posted().map(([, , key]) => key)).toEqual(["key-1", "key-1"]);
    expect(off("Mark done\u2026", "Cancel task\u2026")).toEqual([false, false]);
  });

  it("tries a cancel with no answer again as it was asked, under its key", async () => {
    const openBelow = [{ id: wireId("task", 2), title: "Task 2" }];
    const { posted } = await open({ ...HELD, openBelow }, refusing("/finish", [null, "no answer"]));
    await press("Cancel task\u2026");
    await press("Cancel task and 1 open subtask");
    await press("Try again");
    const asked = ["finish", { outcome: "cancelled", cascade: true }, "key-1"];
    expect(posted()).toEqual([asked, asked]);
  });

  it("offers no try again of what the daemon refused", async () => {
    await open(HELD, refusing("/unassign", ["conflict", "already off"]));
    await press("Unassign lark-1");
    expect(document.body.textContent).toContain("already off");
    expect(button("Try again")).toBeUndefined();
  });

  it("moves focus to the pane as the button that has it goes, and leaves it elsewhere", async () => {
    const { show } = await open();
    act(() => button("Unassign lark-1")?.focus());
    show(FREE);
    expect(document.activeElement?.getAttribute("aria-label")).toBe("The task in full");
    show(HELD);
    act(() => field("Send to").focus());
    show(FREE);
    expect(document.activeElement).toBe(field("Send to"));
  });

  it("moves focus to the pane once Mark done, confirmed, has taken its own button away", async () => {
    const { show } = await open();
    act(() => button("Mark done\u2026")?.focus());
    await press("Mark done\u2026");
    await press("Mark done");
    show({ ...FREE, card: { title: "Sync", state: "done" } });
    expect(button("Mark done\u2026")).toBeUndefined();
    expect(document.activeElement?.getAttribute("aria-label")).toBe("The task in full");
  });

  it("says why an assignment is refused, keeps what was picked, and asks anew under another key", async () => {
    const { posted } = await open(
      FREE,
      refusing("/assign", ["conflict", "already on the task"], ["conflict", "already on the task"]),
    );
    fill("Send to", AGENT);
    await press("Send");
    const said = saidOf(field("Send to"));
    expect([alerts(), said, field("Send to").value]).toEqual([
      ["already on the task"],
      "already on the task",
      AGENT,
    ]);
    await press("Send");
    expect(posted().map(([, , key]) => key)).toEqual(["key-1", "key-2"]);
    fill("Send to", wireId("agent", 1));
    expect(alerts()).toEqual([]);
  });

  it("opens an ended task again with the agent last on it, saying what should change", async () => {
    const { show, posted } = await open(ENDED);
    await press("Open again");
    expect(field("Send to").value).toBe(AGENT);
    fill(CHANGE, " Rhyme it. ");
    await press("Send");
    expect(posted()).toEqual([["reopen", { agentId: AGENT, note: "Rhyme it." }, "key-1"]]);
    expect(document.querySelector("[role=dialog]")).toBeNull();
    show(HELD);
    expect([button("Open again"), off("Mark done\u2026")]).toEqual([undefined, [false]]);
  });

  it("asks anew once the task has run again, though the last try had no answer", async () => {
    const { show, posted } = await open(ENDED, refusing("/reopen", [null, "no answer"]));
    await press("Open again");
    await press("Send");
    show(HELD);
    show({ ...ENDED, past: [pastRow(2, "task_finished"), ...ENDED.past] });
    await press("Open again");
    await press("Send");
    expect(posted().map(([, , key]) => key)).toEqual(["key-1", "key-2"]);
  });

  it("keeps why a task couldn't be opened again out of the form that sends an open one", async () => {
    const { show } = await open(ENDED, refusing("/reopen", [null, "no answer"]));
    await press("Open again");
    await press("Send");
    const said = alerts();
    show(HELD);
    expect([said, alerts()]).toEqual([["no answer"], []]);
  });

  it("picks the last agent to finish its part, before one that was taken off", async () => {
    await open({ ...ENDED, past: [pastRow(1, "unassigned"), pastRow(2, "completed")] });
    await press("Open again");
    expect([field("Send to").value, field(CHANGE).getAttribute("maxlength")]).toEqual([
      AGENT,
      "4000",
    ]);
  });

  it("opens one again with nothing to change, and with no one picked where the last has gone", async () => {
    const { fleet, posted } = await open({ ...ENDED, card: { ...ENDED.card, state: "cancelled" } });
    fleet(1);
    await press("Open again");
    expect([field("Send to").value, off("Send")]).toEqual(["", [true]]);
    fill("Send to", wireId("agent", 1));
    await press("Send");
    expect(posted()).toEqual([["reopen", { agentId: wireId("agent", 1) }, "key-1"]]);
  });

  it("says in the form why a task can't be opened again, and keeps what was typed", async () => {
    await open(ENDED, refusing("/reopen", ["conflict", "its parent task has ended"]));
    await press("Open again");
    fill(CHANGE, "Rhyme it.");
    await press("Send");
    expect([alerts(), field(CHANGE).value, field("Send to").value, off("Send")]).toEqual([
      ["its parent task has ended"],
      "Rhyme it.",
      AGENT,
      [false],
    ]);
  });
});
