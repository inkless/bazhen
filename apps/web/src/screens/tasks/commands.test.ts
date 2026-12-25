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
import { holderRow, pastRow } from "./tasks.fixture.ts";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const { mount, unmount } = mounted();
afterEach(unmount);

/** The task's page, with what can be done to it. */
const Page = ({ task, agents }: Acting) =>
  createElement(TaskPage, { task, agents, now: NOW, commands: useTaskCommands(task) });
const open = actingOn(mount, Page);

const AGENT = wireId("agent", 2);
const CHANGE = "What should change?";
/** "Sync", which agent 1 left, and agent 2 was on to the end. */
const ENDED = {
  card: { title: "Sync", state: "done" as const },
  past: [pastRow(2, "task_finished"), pastRow(1, "unassigned")],
};
const HOW = "To open it again, run bazhen tasks reopen with --to and an agent's name.";
const GONE = `The agent last on it has gone. ${HOW}`;
const said = () => document.querySelector(".task-why")?.textContent;
const alerts = () => [...document.querySelectorAll(".task-problem")].map((e) => e.textContent);

describe("useTaskCommands", () => {
  it("lets nothing else be asked until the page shows the task was cancelled", async () => {
    const { show } = await open();
    await press("Cancel task…");
    await press("Cancel task");
    expect(isOff("Cancel task…")).toBe(true);
    show({ ...HELD, holders: [holderRow(1), holderRow(2)] });
    expect(isOff("Cancel task…")).toBe(false);
  });

  it("tries a cancel with no answer again as it was asked, under its key", async () => {
    const openBelow = [{ id: wireId("task", 2), title: "Task 2" }];
    const { posted } = await open({ ...HELD, openBelow }, refusing("/finish", [null, "no answer"]));
    await press("Cancel task…");
    await press("Cancel task and 1 open subtask");
    expect(document.body.textContent).toContain("Couldn't cancel Sync.");
    await press("Try again");
    const asked = ["finish", { outcome: "cancelled", cascade: true }, "key-1"];
    expect(posted()).toEqual([asked, asked]);
  });

  it("waits for nothing more when a try again finds the task cancelled already", async () => {
    const { show, posted } = await open(HELD, refusing("/finish", [null, "no answer"]));
    await press("Cancel task…");
    await press("Cancel task");
    show({ ...ENDED, card: { title: "Sync", state: "cancelled" } });
    await press("Try again");
    expect(posted()).toHaveLength(2);
    expect(isOff("Open again")).toBe(false);
  });

  it("leaves focus where it was moved to since, as the button that had it goes", async () => {
    const { show } = await open();
    act(() => button("Cancel task…")?.focus());
    const link = document.querySelector<HTMLElement>("a.task-link");
    act(() => link?.focus());
    show(ENDED);
    expect(button("Cancel task…")).toBeUndefined();
    expect(document.activeElement).toBe(link);
  });

  it("moves focus to the pane once Cancel task, confirmed, has taken its own button away", async () => {
    const { show } = await open();
    act(() => button("Cancel task…")?.focus());
    await press("Cancel task…");
    await press("Cancel task");
    show({ ...FREE, card: { title: "Sync", state: "cancelled" } });
    expect(button("Cancel task…")).toBeUndefined();
    expect(document.activeElement?.getAttribute("aria-label")).toBe("The task in full");
  });

  it("opens an ended task again with the agent last on it, saying what should change", async () => {
    const { show, posted } = await open(ENDED);
    await press("Open again");
    expect(saidOf(field(CHANGE))).toBe("It goes to lark-2, last on it.");
    fill(CHANGE, " Rhyme it. ");
    await press("Send");
    expect(posted()).toEqual([["reopen", { agentId: AGENT, note: "Rhyme it." }, "key-1"]]);
    expect(document.querySelector("[role=dialog]")).toBeNull();
    show(HELD);
    expect([button("Open again"), isOff("Cancel task…")]).toEqual([undefined, false]);
  });

  it("asks anew once the task has run again, though the last try had no answer", async () => {
    const { show, posted } = await open(ENDED, refusing("/reopen", [null, "no answer"]));
    await press("Open again");
    await press("Send");
    show(HELD);
    show({ ...ENDED, past: [pastRow(2, "task_finished"), ...ENDED.past] });
    await press("Open again");
    expect(alerts()).toEqual([]);
    await press("Send");
    expect(posted().map(([, , key]) => key)).toEqual(["key-1", "key-2"]);
  });

  it("sends one with no answer again under its key, and one refused under another", async () => {
    const answers = refusing("/reopen", [null, "no answer"], ["conflict", "not now"]);
    const { posted } = await open(ENDED, answers);
    await press("Open again");
    await press("Send");
    await press("Send");
    await press("Send");
    expect(posted().map(([, , key]) => key)).toEqual(["key-1", "key-1", "key-2"]);
  });

  it("goes back to the last on it, before one that finished it an earlier time", async () => {
    const past = [pastRow(2, "unassigned"), pastRow(1, "task_finished")];
    await open({ ...ENDED, past });
    await press("Open again");
    expect(saidOf(field(CHANGE))).toBe("It goes to lark-2, last on it.");
  });

  it("asks from an empty form each time it opens", async () => {
    await open(ENDED);
    await press("Open again");
    fill(CHANGE, "Rhyme it.");
    await press("Cancel");
    await press("Open again");
    expect(field(CHANGE).value).toBe("");
  });

  it("goes back to the last agent to finish its part, before one that was taken off", async () => {
    const past = [pastRow(1, "unassigned"), pastRow(2, "completed")];
    const { posted } = await open({ ...ENDED, card: { ...ENDED.card, state: "cancelled" }, past });
    await press("Open again");
    expect(field(CHANGE).getAttribute("maxlength")).toBe("4000");
    await press("Send");
    expect(posted()).toEqual([["reopen", { agentId: AGENT }, "key-1"]]);
  });

  it("offers no one else once the agent last on it has gone, and says how to open it again", async () => {
    const { fleet } = await open(ENDED);
    expect([isOff("Open again"), said()]).toEqual([false, undefined]);
    fleet(1);
    expect([button("Open again"), said()]).toEqual([undefined, GONE]);
  });

  it("says how to open again one that no agent was on", async () => {
    await open({ ...ENDED, past: [] });
    expect([button("Open again"), said()]).toEqual([undefined, HOW]);
  });

  it("keeps what was typed when the agent goes while the form is open", async () => {
    const { fleet } = await open(ENDED);
    await press("Open again");
    fill(CHANGE, "Rhyme it.");
    fleet(1);
    expect(field(CHANGE).value).toBe("Rhyme it.");
  });

  it("says in the form why a task can't be opened again, and keeps what was typed", async () => {
    await open(ENDED, refusing("/reopen", ["conflict", "its parent task has ended"]));
    await press("Open again");
    fill(CHANGE, "Rhyme it.");
    await press("Send");
    expect([alerts(), field(CHANGE).value, isOff("Send")]).toEqual([
      ["its parent task has ended"],
      "Rhyme it.",
      false,
    ]);
    expect(saidOf(field(CHANGE))).toBe("its parent task has ended It goes to lark-2, last on it.");
    fill(CHANGE, "Rhyme.");
    expect(alerts()).toEqual([]);
  });
});
