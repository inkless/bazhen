// @vitest-environment happy-dom
import { createElement } from "react";
import { afterEach, describe, expect, it } from "vitest";
import { wireId } from "../../subjects/subjects.fixture.ts";
import { mounted } from "../needs-you/needs.fixture.ts";
import { field, fill, isOff, press, refusing, saidOf, taken } from "./forms.fixture.ts";
import { NewTask } from "./NewTask.tsx";
import { taskAgent } from "./tasks.fixture.ts";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const { mount, unmount } = mounted();
afterEach(unmount);

const LARK = taskAgent(wireId("agent", 1), { name: "lark-1" });

/** The dialog, open on the Tasks screen; `answer` makes each reply. */
async function open(answer: (path: string) => unknown = taken) {
  window.history.replaceState(null, "", "/tasks");
  const { fake, render } = mount(answer);
  render(createElement(NewTask, { agents: [LARK] }));
  await press("New task");
  return () => fake.sent.flatMap((s) => (s.type === "act" ? [[s.body, s.key]] : []));
}

const typed = { title: "Sync", brief: "One.\nTwo." };
function write() {
  fill("Title", ` ${typed.title} `);
  fill("Brief", typed.brief);
}
const alerts = () => [...document.querySelectorAll(".task-problem")].map((e) => e.textContent);

/** What describes each field, in turn. */
const said = () => ["Title", "Brief", "Agent", "Role"].map((label) => saidOf(field(label)));

describe("NewTask", () => {
  it("makes a task for no one once it has a title and a brief, and opens its page", async () => {
    const posted = await open();
    fill("Title", "Sync");
    expect(isOff("Create task")).toBe(true);
    write();
    await press("Create task");
    expect([posted(), window.location.pathname]).toEqual([
      [[typed, "key-1"]],
      `/tasks/${wireId("task", 4)}`,
    ]);
  });

  it("gives it to the agent picked, in the role picked", async () => {
    const posted = await open();
    write();
    fill("Agent", LARK.id);
    fill("Role", "lead");
    await press("Create task");
    expect(posted()).toEqual([[{ ...typed, assign: { agentId: LARK.id, role: "lead" } }, "key-1"]]);
  });

  it("makes none for no one while an agent is picked and the roles can't be read", async () => {
    await open(refusing("/v1/roles", ["internal", "no roles"]));
    write();
    expect(isOff("Create task")).toBe(false);
    fill("Agent", LARK.id);
    expect([isOff("Create task"), alerts()]).toEqual([true, ["Couldn't read the roles: no roles"]]);
  });

  it("describes each field by why the task was refused, until one changes", async () => {
    const none = [undefined, undefined, undefined, undefined];
    await open(refusing("/v1/tasks", ["invalid", "too long"]));
    write();
    expect(said()).toEqual(none);
    await press("Create task");
    expect(said()).toEqual(["too long", "too long", "too long", "too long"]);
    fill("Title", "Sync again");
    expect(said()).toEqual(none);
  });

  it("keeps what was typed when refused, and gives its key again only where it had no answer", async () => {
    const posted = await open(
      refusing("/v1/tasks", [null, "not now"], ["conflict", "not now"], [null, "not now"]),
    );
    write();
    await press("Create task");
    expect([
      alerts(),
      saidOf(field("Title")),
      field("Brief").value,
      window.location.pathname,
    ]).toEqual([["not now"], "not now", typed.brief, "/tasks"]);
    await press("Create task");
    await press("Create task");
    expect(posted().map(([, key]) => key)).toEqual(["key-1", "key-1", "key-2"]);
  });
});
