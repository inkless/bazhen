// @vitest-environment happy-dom
import type { RoleDefinition } from "@bazhen/protocol/web";
import { act, createElement } from "react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { ProjectsProvider, useProjects } from "../../shell/project.tsx";
import { savedBody } from "../../shell/projects.fixture.ts";
import { RailLists } from "../../shell/RailLists.tsx";
import { LEAD, roleDefinition, rolesAnswer } from "../../subjects/roles.fixture.ts";
import { wireId } from "../../subjects/subjects.fixture.ts";
import { mounted } from "../needs-you/needs.fixture.ts";
import { NOW, fleetBody, tasksBody, wireAgent } from "./fleet.fixture.ts";
import { RailFleet } from "./RailFleet.tsx";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const { mount, unmount } = mounted();
afterEach(() => {
  unmount();
  vi.useRealTimers();
  window.history.replaceState(null, "", "/");
});

const ENDED = wireAgent(9, { state: "closed" });

/** Types `text` over what `field` holds. */
function type(field: HTMLInputElement | null, text: string) {
  field?.focus();
  Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")?.set?.call(field, text);
  field?.dispatchEvent(new Event("input", { bubbles: true }));
}

/** A button that makes `fern` the current project, outside the rail's lists. */
const PickFern = () => {
  const { pick } = useProjects();
  return createElement(
    "button",
    { onClick: () => pick({ id: "group_fern", name: "fern" }) },
    "Pick fern",
  );
};

/** A button that has just saved `willow`. */
const AddWillow = () => {
  const { add } = useProjects();
  const willow = { id: wireId("proj", 1), name: "willow", folder: "/willow" };
  return createElement("button", { onClick: () => add(willow) }, "Add willow");
};

const WAYS = { startFirst: createElement("button", null, "Start the first") };

function rail(answer?: (path: string) => unknown, roles?: readonly RoleDefinition[] | null) {
  const page = mount(answer, roles);
  const lists = createElement(RailLists, { ways: WAYS }, createElement(RailFleet, { now: NOW }));
  page.render(
    createElement(ProjectsProvider, null, lists, createElement(PickFern), createElement(AddWillow)),
  );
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
    [...page.element.querySelectorAll(".fleet-list button:not(.agent-line-open)")].map(
      (e) => e.textContent,
    );
  /** Moves a mouse over the rail's lists. */
  const point = () =>
    act(
      () =>
        void page.element
          .querySelector(".bz-shell-fleet")
          ?.dispatchEvent(new PointerEvent("pointerover", { bubbles: true, pointerType: "mouse" })),
    );
  const noneSaved = () => act(() => page.fake.view(sub("work.projects"), savedBody([])));
  return { ...page, opens, acts, sub, press, titles, buttons, point, noneSaved };
}

/** `n` ended agents, "lark-1" first. */
const endedAgents = (n: number) =>
  Array.from({ length: n }, (_, i) => wireAgent(i + 1, { state: "closed" }));

/** The rail of a fleet with `count` ended agents, 20 of them shown and more asked for. */
async function endedPage(count: number) {
  const page = rail();
  const { fake, sub, press, element, noneSaved } = page;
  noneSaved();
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

  it("lists only the current project's agents, and draws another's as it is picked", async () => {
    const { fake, sub, press, titles, element } = rail();
    const fern = wireAgent(3, { label: "fern-3", project: "fern" });
    act(() => fake.view(sub("agents"), fleetBody([wireAgent(1), fern, wireAgent(2)])));
    const head = () => element.querySelector(".fleet-list-head")?.textContent;
    const seen = [head(), titles()];
    await press("Pick fern");
    expect([...seen, head(), titles()]).toEqual([
      "lark2 agents",
      ["lark-1", "lark-2"],
      "fern1 agent",
      ["fern-3"],
    ]);
  });

  it("holds no order for a change in another project, and drops what it held as one is picked", async () => {
    const { fake, sub, press, titles, buttons, point } = rail();
    const [one, two] = [wireAgent(1), wireAgent(2)];
    const three = wireAgent(3, { label: "fern-3", project: "fern" });
    const four = wireAgent(4, { label: "fern-4", project: "fern" });
    const show = (...agents: (typeof one)[]) =>
      act(() => fake.view(sub("agents"), fleetBody(agents)));
    show(one, two, three);
    point();
    show(one, two, four, three);
    const seen = [buttons()];
    show(two, one, four, three);
    seen.push(buttons());
    await press("Pick fern");
    expect([...seen, titles(), buttons()]).toEqual([
      [],
      ["1 update held while you look · Re-sort"],
      ["fern-4", "fern-3"],
      [],
    ]);
  });

  it("keeps focus on the button for a new project's first agent as the daemon lists it", async () => {
    const { fake, sub, press, element } = rail();
    act(() => fake.view(sub("agents"), fleetBody([wireAgent(1)])));
    await press("Add willow");
    const first = element.querySelector<HTMLElement>(".fleet-list-empty button");
    first?.focus();
    act(() => fake.view(sub("work.projects"), savedBody([[1, "willow", "grp_willow"]])));
    expect([document.activeElement?.textContent, document.activeElement === first]).toEqual([
      "Start the first",
      true,
    ]);
  });

  it("draws a project's first agent at once, though a pointer is over the rail", async () => {
    const { fake, sub, press, point, titles, buttons } = rail();
    act(() => fake.view(sub("agents"), fleetBody([wireAgent(1)])));
    await press("Add willow");
    point();
    const before = buttons();
    act(() =>
      fake.view(sub("agents"), fleetBody([wireAgent(2, { label: "wren", project: "willow" })])),
    );
    expect([before, titles(), buttons()]).toEqual([["Start the first"], ["wren"], []]);
  });

  it("doesn't say no agents are running before it knows of every project", () => {
    const { fake, sub, element, noneSaved } = rail();
    const said = () => element.querySelector(".fleet-list-note")?.textContent;
    act(() => fake.view(sub("agents"), fleetBody([])));
    const before = said();
    noneSaved();
    expect([before, said()]).toEqual([undefined, "No agents are running."]);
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
    const { fake, sub, press, element, noneSaved } = rail();
    noneSaved();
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
    const { fake, sub, press, buttons, noneSaved } = rail();
    noneSaved();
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
    const { fake, sub, press, element, acts } = rail(answering(() => replies.shift()));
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

/** Answers every read but the roles', which are none, with `answer`'s. */
const answering = (answer: () => unknown) => (path: string) =>
  path === "/v1/roles" ? rolesAnswer([]) : answer();

/** A lead that moved before a worker did, so the fleet lists the worker first. */
const LED = [wireAgent(1), wireAgent(2, { label: "lark-lead", labels: { role: "lead" } })];
const WORKER = roleDefinition("worker");
const BY_FLEET = ["lark-1", "lark-lead"];
const LEAD_FIRST = ["lark-lead", "lark-1"];

const later = (ms = 0) => act(() => vi.advanceTimersByTimeAsync(ms));

describe("RailFleet and the roles", () => {
  it("lists nothing until the roles are read, and then the lead first", async () => {
    const read = Promise.withResolvers<unknown>();
    const { fake, sub, titles, element } = rail(() => read.promise, null);
    act(() => fake.view(sub("agents"), fleetBody(LED)));
    const before = element.querySelector(".fleet-list");
    await act(async () => read.resolve(rolesAnswer([LEAD, WORKER])));
    expect([before, titles()]).toEqual([null, LEAD_FIRST]);
  });

  it("lists the agents once the roles can't be read, in the fleet's order", async () => {
    const { fake, sub, titles } = rail(() => Promise.reject(new Error("no")), null);
    act(() => fake.view(sub("agents"), fleetBody(LED)));
    await act(async () => undefined);
    expect(titles()).toEqual(BY_FLEET);
  });

  it("waits a second for the roles, and moves no line under a pointer as they come late", async () => {
    vi.useFakeTimers();
    const read = Promise.withResolvers<unknown>();
    const { fake, sub, titles, buttons, point, press, element } = rail(() => read.promise, null);
    act(() => fake.view(sub("agents"), fleetBody(LED)));
    await later(999);
    const seen = [titles()];
    await later(1);
    seen.push(titles());
    point();
    read.resolve(rolesAnswer([LEAD, WORKER]));
    await later();
    seen.push(titles(), buttons());
    const icons = element.querySelectorAll(".role-icon").length;
    await press("1 update");
    expect([...seen, icons, titles()]).toEqual([
      [],
      BY_FLEET,
      BY_FLEET,
      ["1 update held while you look · Re-sort"],
      1,
      LEAD_FIRST,
    ]);
  });

  it("follows a role file changed since, as the page is shown again or the daemon is back", async () => {
    const answers = [
      rolesAnswer([LEAD, WORKER]),
      rolesAnswer([
        { ...LEAD, priority: 0 },
        { ...WORKER, icon: "hammer" },
      ]),
      rolesAnswer([{ ...LEAD, priority: 7, icon: null, title: "Captain" }, WORKER]),
    ];
    const { fake, host, sub, titles, element } = rail(() => answers.shift(), null);
    const marks = () => [
      titles(),
      [...element.querySelectorAll(".agent-line")].map(
        (line) => line.querySelectorAll(".role-icon").length,
      ),
      [...element.querySelectorAll(".agent-line-sub")].map((sub_) => sub_.textContent),
    ];
    act(() => fake.view(sub("agents"), fleetBody(LED)));
    await act(async () => undefined);
    const seen = [marks()];
    await act(async () => host.show());
    seen.push(marks());
    await act(async () => fake.up());
    seen.push(marks());
    expect(seen).toEqual([
      [LEAD_FIRST, [1, 0], ["Lead", "Worker"]],
      [BY_FLEET, [1, 1], ["Worker", "Lead"]],
      [LEAD_FIRST, [0, 0], ["Captain", "Worker"]],
    ]);
  });
});
