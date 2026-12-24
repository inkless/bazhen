// @vitest-environment happy-dom
import type { RoleDefinition } from "@bazhen/protocol/web";
import { act, createElement } from "react";
import { afterEach, describe, expect, it } from "vitest";
import { StartAgentContext } from "../../shell/start-agent.ts";
import { roleDefinition } from "../../subjects/roles.fixture.ts";
import { wireId } from "../../subjects/subjects.fixture.ts";
import { mounted } from "../needs-you/needs.fixture.ts";
import { field, fill, isOff, optionsOf, press, refusing, saidOf, taken } from "./forms.fixture.ts";
import { NewTask } from "./NewTask.tsx";
import { taskAgent } from "./tasks.fixture.ts";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const { mount, unmount } = mounted();
afterEach(unmount);

const LARK = taskAgent(wireId("agent", 1), { name: "lark-1" });
const LEAD = taskAgent(wireId("agent", 2), { name: "lark-lead", labels: { role: "lead" } });
const WORDS = "What should be done?";

/** The dialog, open on the Tasks screen; `answer` makes each reply, `start` starts an agent. */
async function open(
  answer: (path: string) => unknown = taken,
  start: (() => void) | null = null,
  roles?: readonly RoleDefinition[],
) {
  window.history.replaceState(null, "", "/tasks");
  const { fake, render } = mount(answer, roles);
  const draw = (agents = [LEAD, LARK]) =>
    render(createElement(StartAgentContext, { value: start }, createElement(NewTask, { agents })));
  draw();
  await press("New task");
  const posted = () => fake.sent.flatMap((s) => (s.type === "act" ? [[s.body, s.key]] : []));
  return { posted, draw };
}

const asked = { title: "Sync", brief: "One.\nTwo." };
function write() {
  fill(WORDS, `${asked.title}\n${asked.brief}`);
  fill("Send to", LARK.id);
}
const alerts = () => [...document.querySelectorAll(".task-problem")].map((e) => e.textContent);

/** What describes each field, in turn. */
const said = () => [WORDS, "Send to"].map((label) => saidOf(field(label)));

describe("NewTask", () => {
  it("sends its words to the agent picked, as a worker, and opens the task's page", async () => {
    const { posted } = await open();
    write();
    await press("Send");
    expect([posted(), window.location.pathname]).toEqual([
      [[{ ...asked, assign: { agentId: LARK.id, role: "worker" } }, "key-1"]],
      `/tasks/${wireId("task", 4)}`,
    ]);
  });

  it("gives it to a lead in the role the lead was started in", async () => {
    const { posted } = await open();
    write();
    fill("Send to", LEAD.id);
    await press("Send");
    expect(posted()).toEqual([[{ ...asked, assign: { agentId: LEAD.id, role: "lead" } }, "key-1"]]);
  });

  it("gives it as a worker's to an agent whose role there is no more", async () => {
    const { posted } = await open(taken, null, [roleDefinition("worker")]);
    write();
    fill("Send to", LEAD.id);
    await press("Send");
    const assign = { agentId: LEAD.id, role: "worker" };
    expect(posted()).toEqual([[{ ...asked, assign }, "key-1"]]);
  });

  it("waits for words and for someone to send them to", async () => {
    await open();
    const seen = [isOff("Send")];
    fill(WORDS, "Sync");
    seen.push(isOff("Send"));
    fill("Send to", LARK.id);
    seen.push(isOff("Send"));
    fill(WORDS, " \n ");
    expect([...seen, isOff("Send")]).toEqual([true, true, false, true]);
  });

  it("sends to no one in place of an agent that ended once picked", async () => {
    const { draw } = await open();
    write();
    draw([LEAD]);
    expect([field("Send to").value, isOff("Send")]).toEqual(["", true]);
  });

  it("starts a new agent from Send to, keeping what was typed and who was picked", async () => {
    let starts = 0;
    await open(taken, () => (starts += 1));
    write();
    fill("Send to", "new");
    expect([optionsOf("Send to"), starts, field(WORDS).value, field("Send to").value]).toEqual([
      ["Choose an agent", "lark-1", "lark-lead", "A new agent"],
      1,
      "Sync\nOne.\nTwo.",
      LARK.id,
    ]);
  });

  it("offers no new agent where none can be started", async () => {
    await open();
    expect(optionsOf("Send to")).toEqual(["Choose an agent", "lark-1", "lark-lead"]);
  });

  it("describes each field by why the task was refused, until one changes", async () => {
    await open(refusing("/v1/tasks", ["invalid", "too long"]));
    write();
    const usual = ["The first line is its title.", undefined];
    expect(said()).toEqual(usual);
    await press("Send");
    expect(said()).toEqual(["too long", "too long"]);
    fill(WORDS, "Sync again");
    expect(said()).toEqual(usual);
  });

  it("keeps what was typed when refused, and gives its key again only where it had no answer", async () => {
    const { posted } = await open(
      refusing("/v1/tasks", [null, "not now"], ["conflict", "not now"], [null, "not now"]),
    );
    write();
    await press("Send");
    expect([alerts(), field(WORDS).value, window.location.pathname]).toEqual([
      ["not now"],
      "Sync\nOne.\nTwo.",
      "/tasks",
    ]);
    await press("Send");
    await press("Send");
    expect(posted().map(([, key]) => key)).toEqual(["key-1", "key-1", "key-2"]);
  });

  it("opens empty again after it was cancelled", async () => {
    await open(refusing("/v1/tasks", ["conflict", "not now"]));
    write();
    await press("Send");
    await press("Cancel");
    await act(async () => {});
    await press("New task");
    expect([field(WORDS).value, field("Send to").value, alerts()]).toEqual(["", "", []]);
  });
});
