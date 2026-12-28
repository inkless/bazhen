// @vitest-environment happy-dom
import { act, createElement, useState } from "react";
import { type Root, createRoot } from "react-dom/client";
import { afterEach, describe, expect, it, vi } from "vitest";
import { fakeHost } from "../host/host.fixture.ts";
import { HostContext } from "../host/hooks.ts";
import { fakeSubjects, wireId } from "../subjects/subjects.fixture.ts";
import { HOLD_MS } from "./keys/hold.ts";
import { ProjectsProvider } from "./project.tsx";
import { type Groups, projectsBody, type Listed, rowsBody } from "./projects.fixture.ts";
import { ProjectSwitcher, type ProjectSwitcherProps } from "./ProjectSwitcher.tsx";
import { navigate } from "./router.tsx";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const roots: Root[] = [];
afterEach(() => {
  for (const root of roots.splice(0)) act(() => root.unmount());
  document.body.replaceChildren();
  vi.useRealTimers();
  window.history.replaceState(null, "", "/");
});

const FLEET: Groups = [
  ["lark", [1, 2]],
  ["Fern", [3, 4]],
];

const dialog = () => document.querySelector("[role=dialog]");
const rows = () => [...document.querySelectorAll<HTMLElement>(".project-row")];
/** Each row's words, without its key. */
const names = () => rows().map((row) => row.textContent.replace(/Ctrl.*/, "").trim());

/** The switcher, its dialog opened and closed as the shell does. */
function Switcher(props: Pick<ProjectSwitcherProps, "isCompact" | "onNew">) {
  const [isOpen, onOpenChange] = useState(false);
  return createElement(ProjectSwitcher, { ...props, isOpen, onOpenChange });
}

/** The switcher over `groups`, agent 2 waiting on the person, on agent 1's page, and what a person does with it. */
function open(groups = FLEET, isCompact = false, onNew?: () => void) {
  act(() => navigate({ name: "agent", id: wireId("agent", 1) }));
  const fake = fakeSubjects();
  const container = document.body.appendChild(document.createElement("div"));
  const root = createRoot(container);
  roots.push(root);
  const switcher = createElement(Switcher, { isCompact, onNew });
  const projects = createElement(ProjectsProvider, null, switcher);
  const page = createElement(fake.Provide, null, projects);
  act(() => root.render(createElement(HostContext, { value: fakeHost().host }, page)));
  act(() => fake.view(1, projectsBody(groups, [2])));
  const list = (...listed: readonly Listed[]) => act(() => fake.view(2, rowsBody(listed)));
  if (groups.length > 0) list([1, "lark"], [2, "Fern"]);
  const button = () => container.querySelector<HTMLElement>("button");
  return {
    list,
    computer: (name: string) => act(() => fake.computer(name)),
    label: () => button()?.textContent.trim(),
    focused: () => document.activeElement === button(),
    press: () => act(() => button()?.click()),
    pick: (name: string) =>
      act(() =>
        rows()
          .find((row) => row.textContent.startsWith(name))
          ?.click(),
      ),
    filter: (text: string) =>
      act(() => {
        const field = document.querySelector<HTMLInputElement>("[role=dialog] input");
        const own = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value");
        own?.set?.call(field, text);
        field?.dispatchEvent(new Event("input", { bubbles: true }));
      }),
    enter: () =>
      act(() => document.querySelector<HTMLFormElement>("[role=dialog] form")?.requestSubmit()),
  };
}

/** Focus moves into the dialog, and back out of it, a frame after it opens or closes. */
const frame = () => act(() => new Promise<void>((done) => requestAnimationFrame(() => done())));

const at = (n: number) => `/agents/${wireId("agent", n)}`;

/** The key drawn beside each project in the dialog, on a compact window or a wider one. */
function keysShown(isCompact: boolean) {
  const { list, press } = open(FLEET, isCompact);
  list([3, "willow"], [1, "lark"]);
  press();
  const keys = rows().map((row) => row.querySelector(".project-key [aria-hidden]")?.textContent);
  act(() => roots.pop()?.unmount());
  return keys;
}

const held = () => document.querySelector(".project-held");
const heldNames = () =>
  [...document.querySelectorAll(".project-held .project-row-name")].map((name) => name.textContent);

/** Mod's keys going down or up, and as long after as it takes to be held. */
const hold = (type: "keydown" | "keyup") =>
  act(() => {
    const both = { ctrlKey: true, shiftKey: true };
    window.dispatchEvent(new KeyboardEvent(type, { key: "Control", ctrlKey: true }));
    window.dispatchEvent(new KeyboardEvent(type, { key: "Shift", ...both }));
    vi.advanceTimersByTime(HOLD_MS);
  });

describe("the project switcher", () => {
  it("says which computer it is of before the project in a compact window alone, once that has a name", () => {
    const labels = [true, false].map((isCompact) => {
      const { computer, label } = open(FLEET, isCompact);
      const unnamed = label();
      computer("Mac");
      return [unnamed, label()];
    });
    expect(labels).toEqual([
      ["Project: lark 2 agents 1 needs you", "Project: Mac: lark 2 agents 1 needs you"],
      ["Project: lark 2 agents 1 needs you", "Project: lark 2 agents 1 needs you"],
    ]);
  });

  it("is the way to make the first project once it is known that there is none", () => {
    let asked = 0;
    const { label, list, press } = open([], false, () => asked++);
    const before = label();
    list();
    press();
    expect([before, label(), dialog(), asked]).toEqual([undefined, "+ New project", null, 1]);
  });

  it("is No project's while its agents are all there are", () => {
    const { label, list } = open([["", [1]]], false, () => undefined);
    list();
    expect(label()).toBe("Project: No project 1 agent");
  });

  it("closes for the form of a new project, which finds focus on the switcher's button", async () => {
    const seen: unknown[] = [];
    const { focused, press } = open(FLEET, false, () => seen.push(dialog(), focused()));
    press();
    await frame();
    act(() =>
      [...document.querySelectorAll<HTMLElement>("[role=dialog] button")]
        .find((one) => one.textContent === "+ New project")
        ?.click(),
    );
    expect(seen).toEqual([null, true]);
  });

  it("lists a project with no agents, and switches to it on the page open", () => {
    const { label, list, press, pick } = open();
    list([3, "willow"], [1, "lark"], [2, "Fern"]);
    press();
    const listed = names();
    pick("willow");
    expect([listed[1], label(), window.location.pathname]).toEqual([
      "willow No agents yet",
      "Project: willow 0 agents",
      at(1),
    ]);
  });

  it("says each project's agents and how many need the person, marking the current one", () => {
    const { label, press } = open();
    press();
    const marked = rows().filter((row) => row.getAttribute("aria-current") === "true");
    expect([label(), names(), marked.length, marked[0]?.textContent.trim()]).toEqual([
      "Project: lark 2 agents 1 needs you",
      [
        "All projects 4 agents 1 needs you",
        "lark 2 agents 1 needs you",
        "Fern 2 agents",
        "No project No agents yet",
      ],
      1,
      expect.stringContaining("lark 2 agents 1 needs you"),
    ]);
  });

  it.each([
    ["a window with room for the rail", false],
    ["a compact window", true],
  ])("shows all projects once they are picked, on the page open, in %s", (_, isCompact) => {
    const { label, press, pick } = open(FLEET, isCompact);
    press();
    pick("All projects");
    const picked = [label(), window.location.pathname];
    press();
    const marked = rows().filter((row) => row.getAttribute("aria-current") === "true");
    expect([...picked, marked.map((row) => row.textContent.startsWith("All projects"))]).toEqual([
      "Project: All projects 4 agents 1 needs you",
      at(1),
      [true],
    ]);
  });

  it("says that Go to switches project too, with its key", () => {
    const { press } = open();
    press();
    expect(document.querySelector(".project-foot")?.textContent).toBe(
      "Go to (Ctrl+Shift+KControl Shift K) switches project too: type its name.",
    );
  });

  it("opens the picked project's first agent in place of the one open, and closes", () => {
    const { label, focused, press, pick } = open();
    press();
    pick("Fern");
    expect([label(), window.location.pathname, dialog(), focused()]).toEqual([
      "Project: Fern 2 agents",
      at(3),
      null,
      true,
    ]);
  });

  it("keeps the agent open when its own project is picked", () => {
    const { press, pick } = open();
    act(() => navigate({ name: "agent", id: wireId("agent", 2) }));
    press();
    pick("lark");
    expect([window.location.pathname, dialog()]).toEqual([at(2), null]);
  });

  it("stays on a page of no agent", () => {
    const { label, press, pick } = open();
    act(() => navigate({ name: "tasks" }));
    press();
    pick("Fern");
    expect([label(), window.location.pathname]).toEqual(["Project: Fern 2 agents", "/tasks"]);
  });

  it("stays on the agent open where a pick opens none", () => {
    const { label, press, pick } = open(FLEET, true);
    press();
    pick("Fern");
    expect([label(), window.location.pathname]).toEqual(["Project: Fern 2 agents", at(1)]);
  });

  it("narrows to the names that hold what is typed, in any case, and Enter picks the first", () => {
    const { label, press, filter, enter } = open();
    press();
    filter("wren");
    const seen: unknown[] = [names(), document.querySelector(".project-none")?.textContent];
    enter();
    seen.push(label());
    filter(" fE");
    seen.push(names());
    enter();
    expect([...seen, label()]).toEqual([
      [],
      "No project matches.",
      "Project: lark 2 agents 1 needs you",
      ["Fern 2 agents"],
      "Project: Fern 2 agents",
    ]);
  });

  it("closes on Esc, and gives focus back to its button", async () => {
    const { focused, press } = open();
    press();
    await frame();
    const seen = [document.activeElement?.closest("[role=dialog]") === dialog(), focused()];
    const esc = new KeyboardEvent("keydown", { key: "Escape", bubbles: true, cancelable: true });
    act(() => {
      document.activeElement?.dispatchEvent(esc);
    });
    await frame();
    expect([...seen, dialog(), focused()]).toEqual([true, false, null, true]);
  });

  it("opens with every project again after one was filtered for", () => {
    const { press, filter, enter } = open();
    press();
    filter("fern");
    enter();
    press();
    expect(names()).toHaveLength(4);
  });

  it("shows the key of each project's place beside it, and none on a compact window", () => {
    expect([keysShown(false), keysShown(true)]).toEqual([
      ["Ctrl+Shift+0", "Ctrl+Shift+1", "Ctrl+Shift+2", "Ctrl+Shift+3"],
      [undefined, undefined, undefined, undefined],
    ]);
  });

  it("lists the projects that have a key while Mod is held, to the eye alone", () => {
    vi.useFakeTimers();
    const { list } = open();
    list([3, "willow"], [1, "lark"]);
    hold("keydown");
    const seen = [
      heldNames(),
      held()?.querySelector("[aria-current]")?.firstElementChild?.textContent,
      held()?.getAttribute("aria-hidden"),
    ];
    hold("keyup");
    expect([...seen, held()]).toEqual([
      ["All projects", "willow", "lark", "No project"],
      "lark",
      "true",
      null,
    ]);
  });
});
