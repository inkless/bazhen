// @vitest-environment happy-dom
import { act, createElement } from "react";
import { type Root, createRoot } from "react-dom/client";
import { afterEach, describe, expect, it, vi } from "vitest";
import { fakeHost } from "../host/host.fixture.ts";
import { HostContext } from "../host/hooks.ts";
import { fakeSubjects, wireId } from "../subjects/subjects.fixture.ts";
import { HOLD_MS } from "./keys/hold.ts";
import { ProjectsProvider } from "./project.tsx";
import { type Groups, projectsBody, type Saved, savedBody } from "./projects.fixture.ts";
import { ProjectSwitcher } from "./ProjectSwitcher.tsx";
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
const names = () => rows().map((row) => row.textContent.trim());

/** The switcher over `groups`, agent 2 waiting on the person, on agent 1's page, and what a person does with it. */
function open(groups = FLEET, isCompact = false, onNew?: () => void) {
  act(() => navigate({ name: "agent", id: wireId("agent", 1) }));
  const fake = fakeSubjects();
  const container = document.body.appendChild(document.createElement("div"));
  const root = createRoot(container);
  roots.push(root);
  const switcher = createElement(ProjectSwitcher, { isCompact, onNew });
  const projects = createElement(ProjectsProvider, null, switcher);
  const page = createElement(fake.Provide, null, projects);
  act(() => root.render(createElement(HostContext, { value: fakeHost().host }, page)));
  act(() => fake.view(1, projectsBody(groups, [2])));
  const button = () => container.querySelector<HTMLElement>("button");
  return {
    saved: (...kept: readonly Saved[]) => act(() => fake.view(2, savedBody(kept))),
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

/** Presses Mod with a digit, giving whether it was taken. */
function mod(digit: number) {
  const init = { code: `Digit${digit}`, key: String(digit), ctrlKey: true, shiftKey: true };
  const event = new KeyboardEvent("keydown", { ...init, cancelable: true });
  act(() => void window.dispatchEvent(event));
  return event.defaultPrevented;
}

const at = (n: number) => `/agents/${wireId("agent", n)}`;

/** The key drawn beside each project in the dialog, on a compact window or a wider one. */
function keysShown(isCompact: boolean) {
  const { saved, press } = open(FLEET, isCompact);
  saved([3, "willow"], [1, "lark", "grp_lark"]);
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
  it("is the way to make the first project once it is known that there is none", () => {
    let asked = 0;
    const { label, saved, press } = open([], false, () => asked++);
    const before = label();
    saved();
    press();
    expect([before, label(), dialog(), asked]).toEqual([undefined, "+ New project", null, 1]);
  });

  it("draws nothing for no project where none can be made", () => {
    const { label, saved } = open([]);
    saved();
    expect(label()).toBeUndefined();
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

  it("lists a saved project with no agents, and switches to it on the page open", () => {
    const { label, saved, press, pick } = open();
    saved([3, "willow"]);
    press();
    const listed = names();
    pick("willow");
    expect([listed[0], label(), window.location.pathname]).toEqual([
      "willow No agents yet Ctrl+Shift+1Control Shift 1",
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
      ["lark 2 agents 1 needs you", "Fern 2 agents"],
      1,
      "lark 2 agents 1 needs you",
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
    expect(names()).toHaveLength(2);
  });

  it("shows the key of each saved project's place beside it, and none on a compact window", () => {
    expect([keysShown(false), keysShown(true)]).toEqual([
      ["Ctrl+Shift+1", "Ctrl+Shift+2", undefined],
      [undefined, undefined, undefined],
    ]);
  });

  it("picks the project of a key pressed while it is open, whatever is filtered for", () => {
    const { label, saved, press, filter } = open();
    saved([1, "lark", "grp_lark"], [2, "Fern", "grp_Fern"]);
    press();
    filter("lark");
    const taken = [mod(3), dialog() === null, mod(2), dialog() === null];
    expect([...taken, label()]).toEqual([true, false, true, true, "Project: Fern 2 agents"]);
  });

  it("lists the projects that have a key while Mod is held, to the eye alone", () => {
    vi.useFakeTimers();
    const { saved } = open();
    saved([3, "willow"], [1, "lark", "grp_lark"]);
    hold("keydown");
    const seen = [
      heldNames(),
      held()?.querySelector("[data-current]")?.firstElementChild?.textContent,
      held()?.getAttribute("aria-hidden"),
    ];
    hold("keyup");
    expect([...seen, held()]).toEqual([["willow", "lark"], "lark", "true", null]);
  });
});
