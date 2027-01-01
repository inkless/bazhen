// @vitest-environment happy-dom
import type { PresetDefinition } from "@bazhen/protocol/web";
import { act, createElement } from "react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { EVERY, ProjectsProvider, useProjects } from "../../shell/project.tsx";
import { type Listed, rowsBody } from "../../shell/projects.fixture.ts";
import { RailLists } from "../../shell/RailLists.tsx";
import { LEAD, presetDefinition, presetsAnswer } from "../../subjects/presets.fixture.ts";
import { wireId } from "../../subjects/subjects.fixture.ts";
import { mounted } from "../needs-you/needs.fixture.ts";
import { NOW, fleetBody, wireAgent } from "./fleet.fixture.ts";
import { RailFleet } from "./RailFleet.tsx";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const { mount, unmount } = mounted();
afterEach(() => {
  unmount();
  vi.useRealTimers();
  window.history.replaceState(null, "", "/");
});

/** Types `text` over what `field` holds. */
function type(field: HTMLInputElement | null, text: string) {
  field?.focus();
  Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")?.set?.call(field, text);
  field?.dispatchEvent(new Event("input", { bubbles: true }));
}

/** A button that makes `fern` the current project, outside the rail's lists. */
const PickFern = () => {
  const { pick } = useProjects();
  return createElement("button", { onClick: () => pick({ id: wireId("proj", 2) }) }, "Pick fern");
};

/** A button that has just made `willow`. */
const AddWillow = () => {
  const { add } = useProjects();
  const willow = { id: wireId("proj", 3), name: "willow", folder: "/willow" };
  return createElement("button", { onClick: () => add(willow) }, "Add willow");
};

/** A button that shows all projects. */
const PickAll = () => {
  const { pick } = useProjects();
  return createElement("button", { onClick: () => pick(EVERY) }, "Pick all");
};

const MADE: readonly Listed[] = [
  [1, "lark"],
  [2, "fern"],
];

const WAYS = { startFirst: createElement("button", null, "Start the first") };

function rail(answer?: (path: string) => unknown, presets?: readonly PresetDefinition[] | null) {
  const page = mount(answer, presets);
  const lists = createElement(RailLists, { ways: WAYS }, createElement(RailFleet, { now: NOW }));
  page.render(
    createElement(
      ProjectsProvider,
      null,
      lists,
      createElement(PickFern),
      createElement(PickAll),
      createElement(AddWillow),
    ),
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
  /** Moves a mouse over the rail's lists, or out of them. */
  const point = (way: "pointerover" | "pointerout" = "pointerover") =>
    act(
      () =>
        void page.element
          .querySelector(".bz-shell-fleet")
          ?.dispatchEvent(new PointerEvent(way, { bubbles: true, pointerType: "mouse" })),
    );
  const list = (...projects: readonly Listed[]) =>
    act(() => page.fake.view(sub("work.projects"), rowsBody(projects)));
  list(...MADE);
  return { ...page, opens, acts, sub, press, titles, buttons, point, list };
}

describe("RailFleet", () => {
  it("lists the live agents by their own names, and reads nothing of their tasks", () => {
    const { fake, sub, opens, titles } = rail();
    act(() => fake.view(sub("agents"), fleetBody([wireAgent(2), wireAgent(1)])));
    expect([titles(), opens("work.assignments")]).toEqual([["@lark-2", "@lark-1"], []]);
  });

  it("lists only the current project's agents, and draws another's as it is picked", async () => {
    const { fake, sub, press, titles, element } = rail();
    const fern = wireAgent(3, { name: "fern-3", project: "fern" });
    act(() => fake.view(sub("agents"), fleetBody([wireAgent(1), fern, wireAgent(2)])));
    const head = () => element.querySelector(".fleet-list-head")?.textContent;
    const seen = [head(), titles()];
    await press("Pick fern");
    expect([...seen, head(), titles()]).toEqual([
      "lark2 agents",
      ["@lark-1", "@lark-2"],
      "fern1 agent",
      ["@fern-3"],
    ]);
  });

  it("lists all projects' agents under their names in the person's order, without those that have none", async () => {
    const { fake, sub, press, titles, element, list } = rail();
    list([3, "willow"], [2, "fern"], [1, "lark"]);
    const fern = wireAgent(3, { name: "fern-3", project: "fern" });
    const none = wireAgent(4, { name: "wren", project: "birch" });
    act(() => fake.view(sub("agents"), fleetBody([wireAgent(1), none, fern, wireAgent(2)])));
    await press("Pick all");
    const heads = [...element.querySelectorAll(".fleet-group-head")].map((e) => e.textContent);
    expect([element.querySelector("h2")?.textContent, heads, titles()]).toEqual([
      "All projects",
      ["fern1", "lark2", "No project1"],
      ["@fern-3", "@lark-1", "@lark-2", "@wren"],
    ]);
  });

  it("lists the pinned agents of all projects above them, each part by its projects, then by priority", async () => {
    const { fake, sub, press, titles, element } = rail(undefined, [LEAD]);
    const lead = { labels: { preset: "lead" }, pinned: true };
    const agents = [
      wireAgent(1),
      wireAgent(2, { pinned: true }),
      wireAgent(3, { name: "lark-lead", ...lead }),
      wireAgent(4, { name: "wren", project: "", pinned: true }),
      wireAgent(5, { name: "fern-lead", project: "fern", ...lead }),
    ];
    act(() => fake.view(sub("agents"), fleetBody(agents)));
    await press("Pick all");
    const all = (selector: string) =>
      [...element.querySelectorAll(selector)].map((e) => e.textContent);
    expect([all(".fleet-group-head"), titles(), all(".agent-line-project")]).toEqual([
      ["Pinned4", "lark1"],
      ["@lark-lead", "@lark-2", "@fern-lead", "@wren", "@lark-1"],
      ["lark", "lark", "fern", "No project"],
    ]);
  });

  it("holds the order of all projects' agents at once while they are looked at", async () => {
    const { fake, sub, press, titles, buttons, point } = rail();
    const [one, two] = [wireAgent(1), wireAgent(2)];
    const three = wireAgent(3, { name: "fern-3", project: "fern" });
    const four = wireAgent(4, { name: "fern-4", project: "fern" });
    const show = (...agents: (typeof one)[]) =>
      act(() => fake.view(sub("agents"), fleetBody(agents)));
    show(one, two, three, four);
    await press("Pick all");
    point();
    show(two, one, four, three);
    const seen = [titles(), buttons()];
    await press("2 updates");
    expect([...seen, titles()]).toEqual([
      ["@lark-1", "@lark-2", "@fern-3", "@fern-4"],
      ["2 updates held while you look · Re-sort"],
      ["@lark-2", "@lark-1", "@fern-4", "@fern-3"],
    ]);
  });

  it.each([
    ["the open agent closed", [2, 3]],
    ["another moved over the open one", [3, 1, 2]],
  ])("takes %s by itself once left, and changes nothing else on the page", async (_, after) => {
    vi.useFakeTimers();
    const path = `/agents/${wireId("agent", 1)}`;
    window.history.replaceState(null, "", path);
    const { fake, sub, titles, buttons, point } = rail();
    const terminal = document.body.appendChild(document.createElement("textarea"));
    act(() => fake.view(sub("agents"), fleetBody([1, 2, 3].map((n) => wireAgent(n)))));
    act(() => terminal.focus());
    const steps = window.history.length;
    point();
    act(() => fake.view(sub("agents"), fleetBody(after.map((n) => wireAgent(n)))));
    const seen = [titles(), buttons()];
    point("pointerout");
    await later(300);
    expect([...seen, titles(), buttons()]).toEqual([
      ["@lark-1", "@lark-2", "@lark-3"],
      ["1 update held while you look · Re-sort"],
      after.map((n) => `@lark-${n}`),
      [],
    ]);
    expect([
      window.location.pathname,
      window.history.length === steps,
      document.activeElement === terminal,
    ]).toEqual([path, true, true]);
  });

  it("holds no order for a change in another project, and drops what it held as one is picked", async () => {
    const { fake, sub, press, titles, buttons, point } = rail();
    const [one, two] = [wireAgent(1), wireAgent(2)];
    const three = wireAgent(3, { name: "fern-3", project: "fern" });
    const four = wireAgent(4, { name: "fern-4", project: "fern" });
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
      ["@fern-4", "@fern-3"],
      [],
    ]);
  });

  it("keeps focus on the button for a new project's first agent as the daemon lists it", async () => {
    const { fake, sub, press, element } = rail();
    act(() => fake.view(sub("agents"), fleetBody([wireAgent(1)])));
    await press("Add willow");
    const first = element.querySelector<HTMLElement>(".fleet-list-empty button");
    first?.focus();
    act(() => fake.view(sub("work.projects"), rowsBody([...MADE, [3, "willow"]])));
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
      fake.view(sub("agents"), fleetBody([wireAgent(2, { name: "wren", project: "willow" })])),
    );
    expect([before, titles(), buttons()]).toEqual([["Start the first"], ["@wren"], []]);
  });

  it("lists every agent that is in none of the projects under No project", () => {
    const { fake, sub, titles, element, list } = rail();
    list();
    const none = wireAgent(3, { name: "wren", project: "" });
    act(() => fake.view(sub("agents"), fleetBody([wireAgent(1), none])));
    expect([element.querySelector("h2")?.textContent, titles()]).toEqual([
      "No project",
      ["@lark-1", "@wren"],
    ]);
  });

  it("opens the agent pressed, and marks it as the one open", async () => {
    const { fake, sub, press, element } = rail();
    act(() => fake.view(sub("agents"), fleetBody([wireAgent(1), wireAgent(2)])));
    await press("@lark-2");
    const marked = [...element.querySelectorAll('[aria-current="page"]')];
    expect([window.location.pathname, marked.map((e) => e.getAttribute("aria-label"))]).toEqual([
      `/agents/${wireId("agent", 2)}`,
      ["agent lark-2, working"],
    ]);
  });

  it("unpins the agent whose pin is pressed, and opens none", async () => {
    const { fake, sub, element, acts } = rail(answering(() => ({ eventIds: [] })));
    const agents = [wireAgent(1, { pinned: true }), wireAgent(2, { pinned: true })];
    act(() => fake.view(sub("agents"), fleetBody(agents)));
    await act(async () =>
      element.querySelector<HTMLElement>('[aria-label="Unpin @lark-2"]')?.click(),
    );
    expect([acts(), window.location.pathname]).toEqual([
      [[`/v1/agents/${wireId("agent", 2)}/pin`, { pinned: false }]],
      "/",
    ]);
  });

  it("says why the agents can't be read, in place of a list", () => {
    const { fake, sub, element } = rail();
    act(() => fake.gone(sub("agents"), "unknown_view"));
    expect([
      element.querySelector("[role=alert]")?.textContent,
      element.querySelector(".fleet-list"),
    ]).toEqual([expect.stringMatching(/^Couldn't read the fleet: ./), null]);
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

/** Answers every read but the presets', which are none, with `answer`'s. */
const answering = (answer: () => unknown) => (path: string) =>
  path === "/v1/presets" ? presetsAnswer([]) : answer();

/** A lead that moved before a worker did, so the fleet lists the worker first. */
const LED = [wireAgent(1), wireAgent(2, { name: "lark-lead", labels: { preset: "lead" } })];
const WORKER = presetDefinition("worker");
const BY_FLEET = ["@lark-1", "@lark-lead"];
const LEAD_FIRST = ["@lark-lead", "@lark-1"];

const later = (ms = 0) => act(() => vi.advanceTimersByTimeAsync(ms));

describe("RailFleet and the roles", () => {
  it("lists nothing until the presets are read, and then the lead first", async () => {
    const read = Promise.withResolvers<unknown>();
    const { fake, sub, titles, element } = rail(() => read.promise, null);
    act(() => fake.view(sub("agents"), fleetBody(LED)));
    const before = element.querySelector(".fleet-list");
    await act(async () => read.resolve(presetsAnswer([LEAD, WORKER])));
    expect([before, titles()]).toEqual([null, LEAD_FIRST]);
  });

  it("lists the agents once the roles can't be read, in the fleet's order", async () => {
    const { fake, sub, titles } = rail(() => Promise.reject(new Error("no")), null);
    act(() => fake.view(sub("agents"), fleetBody(LED)));
    await act(async () => undefined);
    expect(titles()).toEqual(BY_FLEET);
  });

  it("waits a second for the presets, and moves no line under a pointer as they come late", async () => {
    vi.useFakeTimers();
    const read = Promise.withResolvers<unknown>();
    const { fake, sub, titles, buttons, point, press, element } = rail(() => read.promise, null);
    act(() => fake.view(sub("agents"), fleetBody(LED)));
    await later(999);
    const seen = [titles()];
    await later(1);
    seen.push(titles());
    point();
    read.resolve(presetsAnswer([LEAD, WORKER]));
    await later();
    seen.push(titles(), buttons());
    const icons = element.querySelectorAll(".preset-icon").length;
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

  it("follows a preset file changed since, as the page is shown again or the daemon is back", async () => {
    const answers = [
      presetsAnswer([LEAD, WORKER]),
      presetsAnswer([
        { ...LEAD, priority: 0 },
        { ...WORKER, icon: "hammer" },
      ]),
      presetsAnswer([{ ...LEAD, priority: 7, icon: null, title: "Captain" }, WORKER]),
    ];
    const { fake, host, sub, titles, element } = rail(() => answers.shift(), null);
    const marks = () => [
      titles(),
      [...element.querySelectorAll(".agent-line")].map(
        (line) => line.querySelectorAll(".preset-icon").length,
      ),
      [...element.querySelectorAll(".agent-line-preset")].map((preset) => preset.textContent),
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
