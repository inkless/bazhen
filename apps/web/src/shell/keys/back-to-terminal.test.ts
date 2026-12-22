// @vitest-environment happy-dom
import { act, createElement } from "react";
import { type Root, createRoot } from "react-dom/client";
import { afterEach, describe, expect, it, vi } from "vitest";
import { fakeHost } from "../../host/host.fixture.ts";
import { HostContext } from "../../host/hooks.ts";
import { fakeSubjects, wireId } from "../../subjects/subjects.fixture.ts";
import { ProjectsProvider } from "../project.tsx";
import { projectsBody } from "../projects.fixture.ts";
import { navigate } from "../router.tsx";
import { focusOnceDrawn, useBackToTerminal } from "./back-to-terminal.ts";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const roots: Root[] = [];

afterEach(() => {
  for (const root of roots.splice(0)) act(() => root.unmount());
  vi.useRealTimers();
  document.body.replaceChildren();
  window.history.replaceState(null, "", "/");
});

/** Draws a terminal, and gives whether focus is in it once the page has been told. */
async function drawTerminal() {
  const host = document.createElement("div");
  host.className = "terminal-host";
  const input = host.appendChild(document.createElement("textarea"));
  input.className = "xterm-helper-textarea";
  document.body.append(host);
  await new Promise<void>((resolve) => {
    queueMicrotask(resolve);
  });
  const focused = document.activeElement === input;
  host.remove();
  return focused;
}

describe("focusOnceDrawn", () => {
  it("puts focus in the terminal once it is drawn, and only then", async () => {
    focusOnceDrawn();
    expect([await drawTerminal(), await drawTerminal()]).toEqual([true, false]);
  });

  it.each([
    ["a key", "keydown", "/"],
    ["a press", "pointerdown", "/"],
    ["a move to another page", "popstate", "/tasks"],
  ])("gives up on %s", async (_, type, path) => {
    focusOnceDrawn();
    window.history.replaceState(null, "", path);
    window.dispatchEvent(new Event(type));
    const focused = [await drawTerminal()];
    focusOnceDrawn();
    focused.push(await drawTerminal());
    expect(focused).toEqual([false, true]);
  });

  it("gives up on a terminal not drawn within ten seconds", async () => {
    vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
    focusOnceDrawn();
    vi.advanceTimersByTime(9_999);
    const focused = [await drawTerminal()];
    focusOnceDrawn();
    vi.advanceTimersByTime(10_000);
    focused.push(await drawTerminal());
    expect(focused).toEqual([true, false]);
  });
});

/** The body of the shells view, with shell 1 in `state`, or none. */
const shells = (state?: string) => ({
  fields: { shellCount: state === undefined ? 0 : 1 },
  lists: {
    folders: [],
    shells: [state].flatMap((now) => (now === undefined ? [] : [{ ...SHELL, state: now }])),
  },
});

const SHELL = {
  busy: false,
  creatingSince: null,
  currentCwd: null,
  cwd: "/srv",
  environmentId: wireId("env", 1),
  generation: 1,
  givenUp: false,
  id: wireId("term", 1),
  label: "one",
  linkedAgentId: null,
  name: null,
  needsRestart: false,
  openedAt: null,
  retypeable: false,
  started: true,
};

/** Draws the way back over the live agents and shells a test shows. */
function drawBack() {
  const fake = fakeSubjects();
  const way: { back: () => boolean } = { back: () => false };
  const Way = () => {
    way.back = useBackToTerminal(() => {});
    return null;
  };
  const root = createRoot(document.createElement("div"));
  roots.push(root);
  const projects = createElement(ProjectsProvider, null, createElement(Way));
  const page = createElement(fake.Provide, null, projects);
  act(() => root.render(createElement(HostContext, { value: fakeHost().host }, page)));
  const view = (name: string, body: Parameters<typeof fake.view>[1]) => {
    const opened = fake.sent.filter((s) => s.type === "open").find((s) => s.view === name);
    act(() => fake.view(Number(opened?.sub), body));
  };
  /** Goes back from Tasks, giving whether there was a terminal to go to, and the page's path. */
  const fromTasks = () => {
    act(() => navigate({ name: "tasks" }));
    let went = false;
    act(() => {
      went = way.back();
    });
    return [went, window.location.pathname];
  };
  return { view, fromTasks };
}

describe("useBackToTerminal", () => {
  it("goes to the agent last shown while it is live, and stays put once it has ended", () => {
    const { view, fromTasks } = drawBack();
    const agent = wireId("agent", 1);
    act(() => navigate({ name: "agent", id: agent }));
    view("agents", projectsBody([["lark", [1, 2]]]));
    const seen = [fromTasks()];
    view("agents", projectsBody([["lark", [2]]]));
    seen.push(fromTasks());
    expect(seen).toEqual([
      [true, `/agents/${agent}`],
      [false, "/tasks"],
    ]);
  });

  it("goes to the shell last shown while it runs, and stays put once it is lost or closed", () => {
    const { view, fromTasks } = drawBack();
    act(() => navigate({ name: "shell", id: SHELL.id }));
    const seen = ["running", "lost", undefined].map((state) => {
      view("shells", shells(state));
      return fromTasks();
    });
    expect(seen).toEqual([
      [true, `/shells/${SHELL.id}`],
      [false, "/tasks"],
      [false, "/tasks"],
    ]);
  });
});
