// @vitest-environment happy-dom
import { act, createElement } from "react";
import { afterEach, describe, expect, it } from "vitest";
import { wireId } from "../../subjects/subjects.fixture.ts";
import { mounted } from "../needs-you/needs.fixture.ts";
import { NOW, fleetBody, tasksBody, wireAgent } from "./fleet.fixture.ts";
import { RailFleet } from "./RailFleet.tsx";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const { mount, unmount } = mounted();
afterEach(() => {
  unmount();
  window.history.replaceState(null, "", "/");
});

const ENDED = wireAgent(9, { state: "closed" });

/** Types `text` over what `field` holds. */
function type(field: HTMLInputElement | null, text: string) {
  field?.focus();
  Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")?.set?.call(field, text);
  field?.dispatchEvent(new Event("input", { bubbles: true }));
}

function rail(answer?: (path: string) => unknown) {
  const page = mount(answer);
  page.render(createElement(RailFleet, { now: NOW }));
  /** The subscriptions opened of `view`, each with its args. */
  const opens = (view: string) =>
    page.fake.sent.flatMap((s) => (s.type === "open" && s.view === view ? [s] : []));
  /** Each action posted, as its path and body. */
  const acts = () => page.fake.sent.flatMap((s) => (s.type === "act" ? [[s.path, s.body]] : []));
  const sub = (view: string, n = 0) => opens(view)[n]?.sub ?? -1;
  const press = (label: string) =>
    act(async () => {
      [...page.element.querySelectorAll("button")]
        .find((b) => b.textContent.startsWith(label))
        ?.click();
    });
  const titles = () =>
    [...page.element.querySelectorAll(".agent-line-title")].map((e) => e.textContent);
  const buttons = () =>
    [...page.element.querySelectorAll("button:not(.agent-line-open)")].map((e) => e.textContent);
  return { ...page, opens, acts, sub, press, titles, buttons };
}

/** `n` ended agents, "lark-1" first. */
const endedAgents = (n: number) =>
  Array.from({ length: n }, (_, i) => wireAgent(i + 1, { state: "closed" }));

/** The rail of a fleet with `count` ended agents, 20 of them shown and more asked for. */
async function endedPage(count: number) {
  const page = rail();
  const { fake, sub, press, element } = page;
  act(() => fake.view(sub("agents"), fleetBody([], [], { endedCount: count })));
  await press("Show ended");
  act(() => fake.view(sub("agents", 1), fleetBody([], endedAgents(20))));
  act(() => element.querySelector<HTMLElement>(".fleet-list-ended:last-child button")?.focus());
  await press("Show more");
  return page;
}

describe("RailFleet", () => {
  it("lists the live agents, titled by their tasks once those are known", () => {
    const { fake, sub, titles } = rail();
    act(() => fake.view(sub("agents"), fleetBody([wireAgent(2), wireAgent(1)])));
    const before = titles();
    act(() => fake.view(sub("work.assignments"), tasksBody({ 1: "Merge the log" })));
    expect([before, titles()]).toEqual([
      ["lark-2", "lark-1"],
      ["lark-2", "Merge the log"],
    ]);
  });

  it("opens the agent pressed, and marks it as the one open", async () => {
    const { fake, sub, press, element } = rail();
    act(() => fake.view(sub("agents"), fleetBody([wireAgent(1), wireAgent(2)])));
    await press("lark-2");
    const marked = [...element.querySelectorAll('[aria-current="page"]')];
    expect([window.location.pathname, marked.map((e) => e.getAttribute("aria-label"))]).toEqual([
      `/agents/${wireId("agent", 2)}`,
      ["lark-2, working"],
    ]);
  });

  it("asks for ended agents only while they are shown, never reading the live ones again", async () => {
    const { fake, sub, opens, press, titles } = rail();
    act(() => fake.view(sub("agents"), fleetBody([wireAgent(1)], [], { endedCount: 1 })));
    await press("Show ended");
    act(() => fake.view(sub("agents", 1), fleetBody([], [ENDED])));
    const shown = titles();
    await press("Hide ended");
    expect([opens("agents").map((s) => s.args), shown, titles()]).toEqual([
      [
        { live: 200, ended: 0 },
        { live: 0, ended: 20 },
      ],
      ["lark-1", "lark-9"],
      ["lark-1"],
    ]);
  });

  it("says whether the ended agents are shown", async () => {
    const { fake, sub, press, element } = rail();
    act(() => fake.view(sub("agents"), fleetBody([], [], { endedCount: 1 })));
    const expanded = () => element.querySelector("[aria-expanded]")?.getAttribute("aria-expanded");
    const before = expanded();
    await press("Show ended");
    expect([before, expanded()]).toEqual(["false", "true"]);
  });

  it("keeps the ended agents drawn while more of them load", async () => {
    const { opens, titles } = await endedPage(30);
    expect([opens("agents").at(-1)?.args, titles().length]).toEqual([{ live: 0, ended: 40 }, 20]);
  });

  it("keeps Show more focused while more load, then moves to the first of the last ones", async () => {
    const { fake, sub, buttons } = await endedPage(30);
    const focused = [document.activeElement?.textContent];
    act(() => fake.view(sub("agents", 2), fleetBody([], endedAgents(30))));
    focused.push(document.activeElement?.querySelector(".agent-line-title")?.textContent);
    expect([focused, buttons()]).toEqual([["Show more", "lark-21"], ["Hide ended"]]);
  });

  it("offers no ended agents where there are none, and no more than the daemon gave", async () => {
    const { fake, sub, press, buttons } = rail();
    act(() => fake.view(sub("agents"), fleetBody([])));
    const none = buttons();
    act(() => fake.view(sub("agents"), fleetBody([], [], { endedCount: 30 })));
    await press("Show ended");
    act(() => fake.view(sub("agents", 1), fleetBody([], endedAgents(19))));
    expect([none, buttons()]).toEqual([[], ["Hide ended"]]);
  });

  it("says why the agents can't be read, in place of a list", () => {
    const { fake, sub, element } = rail();
    act(() => fake.gone(sub("agents"), "unknown_view"));
    expect([
      element.querySelector("[role=alert]") === null,
      element.querySelector(".fleet-list"),
    ]).toEqual([false, null]);
  });

  it("renames an agent in its line's place on F2, saying beside the field why a name is refused", async () => {
    const renamed = { agentId: wireId("agent", 1), eventIds: [] };
    const taken = { problem: { code: "conflict", message: "wren is another agent's name." } };
    const replies = [Promise.reject(Object.assign(new Error("no"), taken)), renamed];
    const { fake, sub, press, element, acts } = rail(() => replies.shift());
    act(() => fake.view(sub("agents"), fleetBody([wireAgent(1)])));
    const line = () => element.querySelector<HTMLElement>(".agent-line-open");
    act(() => line()?.focus());
    act(
      () => void line()?.dispatchEvent(new KeyboardEvent("keydown", { key: "F2", bubbles: true })),
    );
    const field = element.querySelector("input");
    act(() => type(field, "wren"));
    await press("Save");
    const said = element.querySelector("form [role=alert]")?.textContent;
    act(() => type(field, "wren-2"));
    await press("Save");
    const path = `/v1/agents/${wireId("agent", 1)}/rename`;
    expect([said, acts(), document.activeElement === line()]).toEqual([
      expect.stringContaining("wren is another agent's name."),
      [
        [path, { name: "wren" }],
        [path, { name: "wren-2" }],
      ],
      true,
    ]);
  });
});
