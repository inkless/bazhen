// @vitest-environment happy-dom
import { createElement } from "react";
import { afterEach, describe, expect, it } from "vitest";
import { wireId } from "../../subjects/subjects.fixture.ts";
import { NOW } from "../fleet/fleet.fixture.ts";
import { mounted } from "../needs-you/needs.fixture.ts";
import { type Acting, HELD, actingOn } from "./acts.fixture.ts";
import { useTaskCommands } from "./commands.ts";
import { acts, choose, field, fill, isOff, press, refusing, saidOf } from "./forms.fixture.ts";
import { TaskPage } from "./TaskPage.tsx";
import { holderRow, pastRow } from "./tasks.fixture.ts";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const { mount, unmount } = mounted();
afterEach(unmount);

/** The task's page, with what can be done to it. */
const Page = ({ task, agents }: Acting) =>
  createElement(TaskPage, {
    task,
    size: "large",
    agents,
    now: NOW,
    commands: useTaskCommands(task),
  });
const open = actingOn(mount, Page);

const CHANGE = "What should change?";
/** "Sync", which agent 1 left, and agent 2 was on to the end. */
const ENDED = {
  card: { title: "Sync", state: "done" as const },
  past: [pastRow(2, "task_finished"), pastRow(1, "unassigned")],
};
const BACK =
  "It goes back to the agent last on it. If that agent has gone or has another task, it opens with no one on it.";
const alerts = () => [...document.querySelectorAll(".task-problem")].map((e) => e.textContent);

describe("useTaskCommands", () => {
  it("lets nothing else be asked until the page shows the task was cancelled", async () => {
    const { show } = await open();
    await choose("Cancel task…");
    await press("Cancel task");
    expect(await acts()).toEqual([["Cancel task…", true]]);
    show({ ...HELD, holders: [holderRow(1), holderRow(2)] });
    expect(await acts()).toEqual([["Cancel task…", false]]);
  });

  it("tries one with no answer again under its key, and waits for nothing the page showed before", async () => {
    const { show, posted } = await open(HELD, refusing("/finish", [null, "no answer"]));
    await choose("Cancel task…");
    await press("Cancel task");
    show(ENDED);
    await press("Try again");
    expect(posted().map(([, , key]) => key)).toEqual(["key-1", "key-1"]);
    expect(await acts()).toEqual([["Open again", false]]);
  });

  it("tries a cancel with no answer again as it was asked, under its key", async () => {
    const openBelow = [{ id: wireId("task", 2), shortId: null, title: "Task 2" }];
    const { posted } = await open({ ...HELD, openBelow }, refusing("/finish", [null, "no answer"]));
    await choose("Cancel task…");
    await press("Cancel task and 1 open subtask");
    expect(document.body.textContent).toContain("Couldn't cancel Sync.");
    await press("Try again");
    const asked = ["finish", { outcome: "cancelled", cascade: true }, "key-1"];
    expect(posted()).toEqual([asked, asked]);
  });

  it("opens an ended task again, saying what should change and that its agent gets it back", async () => {
    const { show, posted } = await open(ENDED);
    await choose("Open again");
    expect(saidOf(field(CHANGE))).toBe(BACK);
    expect(field(CHANGE).getAttribute("maxlength")).toBe("4000");
    fill(CHANGE, " Rhyme it. ");
    await press("Send");
    expect(posted()).toEqual([["reopen", { note: "Rhyme it." }, "key-1"]]);
    expect(document.querySelector("[role=dialog]")).toBeNull();
    show(HELD);
    expect(await acts()).toEqual([["Cancel task…", false]]);
  });

  it("asks anew once the task has run again, though the last try had no answer", async () => {
    const { show, posted } = await open(ENDED, refusing("/reopen", [null, "no answer"]));
    await choose("Open again");
    fill(CHANGE, "Rhyme it.");
    await press("Send");
    show(HELD);
    show({ ...ENDED, past: [pastRow(2, "task_finished"), ...ENDED.past] });
    await choose("Open again");
    expect([alerts(), field(CHANGE).value]).toEqual([[], ""]);
    fill(CHANGE, "Rhyme it.");
    await press("Send");
    expect(posted().map(([, , key]) => key)).toEqual(["key-1", "key-2"]);
  });

  it("sends one with no answer again under its key, and one refused under another", async () => {
    const answers = refusing("/reopen", [null, "no answer"], ["conflict", "not now"]);
    const { posted } = await open(ENDED, answers);
    await choose("Open again");
    await press("Send");
    await press("Send");
    await press("Send");
    expect(posted().map(([, , key]) => key)).toEqual(["key-1", "key-1", "key-2"]);
  });

  it("asks for the same with nothing to change, whether or not its last agent is still there", async () => {
    const { fleet, posted } = await open({ ...ENDED, past: [] });
    fleet();
    await choose("Open again");
    await press("Send");
    expect(posted()).toEqual([["reopen", {}, "key-1"]]);
  });

  it("says in the form why a task can't be opened again, and keeps what was typed", async () => {
    await open(ENDED, refusing("/reopen", ["conflict", "its parent task has ended"]));
    await choose("Open again");
    fill(CHANGE, "Rhyme it.");
    await press("Send");
    expect([alerts(), field(CHANGE).value, isOff("Send")]).toEqual([
      ["its parent task has ended"],
      "Rhyme it.",
      false,
    ]);
    expect(saidOf(field(CHANGE))).toBe(`its parent task has ended ${BACK}`);
    fill(CHANGE, "Rhyme.");
    expect(alerts()).toEqual([]);
  });
});
