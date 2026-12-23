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

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const { mount, unmount } = mounted();
afterEach(unmount);

/** The task's page, with what can be done to it. */
const Page = ({ task, agents }: Acting) =>
  createElement(TaskPage, { task, agents, now: NOW, commands: useTaskCommands(task) });
const open = actingOn(mount, Page);

const off = (...labels: string[]) => labels.map(isOff);
const AGENT = wireId("agent", 2);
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
    act(() => field("Agent").focus());
    show(FREE);
    expect(document.activeElement).toBe(field("Agent"));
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
    fill("Agent", AGENT);
    fill("Role", "lead");
    await press("Assign");
    const said = saidOf(field("Agent"));
    expect([alerts(), said, field("Agent").value, field("Role").value]).toEqual([
      ["already on the task"],
      "already on the task",
      AGENT,
      "lead",
    ]);
    await press("Assign");
    expect(posted().map(([, , key]) => key)).toEqual(["key-1", "key-2"]);
    fill("Role", "worker");
    expect(alerts()).toEqual([]);
  });
});
