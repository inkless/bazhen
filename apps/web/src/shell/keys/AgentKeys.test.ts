// @vitest-environment happy-dom
import { act, createElement } from "react";
import { type Root, createRoot } from "react-dom/client";
import { afterEach, describe, expect, it } from "vitest";
import { fakeHost } from "../../host/host.fixture.ts";
import { HostContext } from "../../host/hooks.ts";
import type { Host } from "../../host/host.ts";
import { fakeSubjects, wireId } from "../../subjects/subjects.fixture.ts";
import { EVERY, ProjectsProvider } from "../project.tsx";
import { type Groups, projectsBody, rowsBody } from "../projects.fixture.ts";
import { navigate } from "../router.tsx";
import { ToastsProvider } from "../toasts.tsx";
import { AgentKeys } from "./AgentKeys.tsx";
import { AppKeysProvider } from "./AppKeys.tsx";
import { appKeyHandlers } from "./listen.ts";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const roots: Root[] = [];
afterEach(() => {
  for (const root of roots.splice(0)) act(() => root.unmount());
  window.history.replaceState(null, "", "/");
});

/** The keys over the live agents of `groups`; what it gives draws others in their place. */
const fleets = (...groups: Groups) => drawn(...groups).show;

/** The same, with what the keys do and what they asked of the daemon. */
function drawn(...groups: Groups) {
  return drawnOn(fakeHost().host, ...groups);
}

/** The same on a device that had all projects shown last. */
function showingAll(...groups: Groups) {
  const { host, stored } = fakeHost();
  stored.set("bazhen.project", EVERY.id);
  return drawnOn(host, ...groups);
}

function drawnOn(host: Host, ...groups: Groups) {
  const fake = fakeSubjects();
  const handlers = appKeyHandlers(() => undefined);
  const root = createRoot(document.createElement("div"));
  roots.push(root);
  const keys = createElement(AppKeysProvider, { handlers }, createElement(AgentKeys));
  const projects = createElement(ProjectsProvider, null, keys);
  const page = createElement(fake.Provide, null, createElement(ToastsProvider, null, projects));
  act(() => root.render(createElement(HostContext, { value: host }, page)));
  const show = (...live: Groups) => act(() => fake.view(1, projectsBody(live)));
  show(...groups);
  const names = [...new Set(groups.map(([name]) => name))];
  act(() => fake.view(2, rowsBody(names.map((name, at) => [at + 1, name] as const))));
  return { show, handlers, fake };
}

const fleet = (...live: number[]) =>
  fleets(...(live.length === 0 ? [] : [["lark", live] as const]));

/** Presses Mod+`key`, giving whether the app took it, and the page's path after. */
function mod(key: "ArrowUp" | "ArrowDown" | "Semicolon") {
  const init = { code: key, key, ctrlKey: true, shiftKey: true, cancelable: true };
  const event = new KeyboardEvent("keydown", init);
  act(() => void window.dispatchEvent(event));
  return [event.defaultPrevented, window.location.pathname];
}

const open = (n: number) => act(() => navigate({ name: "agent", id: wireId("agent", n) }));

const at = (n: number) => `/agents/${wireId("agent", n)}`;

describe("AgentKeys", () => {
  it("opens the next and the previous live agent in the fleet's order, going round", () => {
    fleet(2, 1, 3);
    act(() => navigate({ name: "agent", id: wireId("agent", 1) }));
    const paths = [mod("ArrowDown"), mod("ArrowDown"), mod("ArrowUp"), mod("ArrowUp")];
    expect(paths.map(([, path]) => path)).toEqual([at(3), at(2), at(3), at(1)]);
  });

  it("goes round inside the project of the agent open", () => {
    fleets(["lark", [1, 2]], ["fern", [3, 4]]);
    act(() => navigate({ name: "agent", id: wireId("agent", 4) }));
    const paths = [mod("ArrowDown"), mod("ArrowDown"), mod("ArrowUp"), mod("ArrowUp")];
    expect(paths.map(([, path]) => path)).toEqual([at(3), at(4), at(3), at(4)]);
  });

  it("goes from one project's last agent to the next one's first while all are shown, and round", () => {
    showingAll(["lark", [1, 2]], ["willow", []], ["fern", [3]]);
    open(1);
    const on = [mod("ArrowDown"), mod("ArrowDown"), mod("ArrowDown")];
    const back = [mod("ArrowUp"), mod("ArrowUp")];
    expect([...on, ...back].map(([, path]) => path)).toEqual([at(2), at(3), at(1), at(3), at(2)]);
  });

  it("goes through the pinned agents of every project first while all are shown, and round", () => {
    const groups = [
      ["lark", [1, 2]],
      ["fern", [3, 4]],
    ] as const;
    const { fake } = showingAll(...groups);
    act(() => fake.view(1, projectsBody(groups, [], 0, [2, 4])));
    open(2);
    const on = ["ArrowDown", "ArrowDown", "ArrowDown", "ArrowDown"] as const;
    expect(on.map((key) => mod(key)[1])).toEqual([at(4), at(1), at(3), at(2)]);
  });

  it("starts at the first going on and the last going back, from a page of no agent", () => {
    fleet(2, 1, 3);
    act(() => navigate({ name: "tasks" }));
    const [, next] = mod("ArrowDown");
    act(() => navigate({ name: "tasks" }));
    const [, previous] = mod("ArrowUp");
    expect([next, previous]).toEqual([at(2), at(3)]);
  });

  it("goes back to the last agent shown, of any project, and again to return", () => {
    fleets(["lark", [1, 2]], ["fern", [3]]);
    open(1);
    open(3);
    const paths = [mod("Semicolon"), mod("Semicolon")];
    act(() => navigate({ name: "tasks" }));
    paths.push(mod("Semicolon"));
    expect(paths).toEqual([
      [true, at(1)],
      [true, at(3)],
      [true, at(3)],
    ]);
  });

  it("leaves the last agent's key to the page before another is shown, and once that one has ended", () => {
    const show = fleets(["lark", [1, 2]]);
    open(1);
    const pressed = [mod("Semicolon")];
    open(2);
    show(["lark", [2]]);
    pressed.push(mod("Semicolon"));
    show(["lark", [1, 2]]);
    pressed.push(mod("Semicolon"));
    expect(pressed).toEqual([
      [false, at(1)],
      [false, at(2)],
      [true, at(1)],
    ]);
  });

  it("pins the live agent shown, and has nothing to pin on another page", async () => {
    const { handlers, fake } = drawn(["lark", [1, 2]]);
    act(() => navigate({ name: "tasks" }));
    const elsewhere = handlers.handler("agent.pin");
    open(2);
    await act(async () => handlers.handler("agent.pin")?.());
    const asked = fake.sent.filter((s) => s.type === "act").map((s) => [s.path, s.body]);
    expect([elsewhere, asked]).toEqual([
      undefined,
      [[`/v1/agents/${wireId("agent", 2)}/pin`, expect.objectContaining({ pinned: true })]],
    ]);
  });

  it("leaves its keys to the page while no agent is live", () => {
    fleet();
    act(() => navigate({ name: "tasks" }));
    expect([mod("ArrowDown"), mod("ArrowUp")]).toEqual([
      [false, "/tasks"],
      [false, "/tasks"],
    ]);
  });
});
