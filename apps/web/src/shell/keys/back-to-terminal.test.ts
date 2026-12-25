// @vitest-environment happy-dom
import { act, createElement } from "react";
import { type Root, createRoot } from "react-dom/client";
import { afterEach, describe, expect, it, vi } from "vitest";
import { fakeHost } from "../../host/host.fixture.ts";
import { HostContext } from "../../host/hooks.ts";
import { fakeSubjects, wireId } from "../../subjects/subjects.fixture.ts";
import { ProjectsProvider } from "../project.tsx";
import { projectsBody, rowsBody } from "../projects.fixture.ts";
import { navigate } from "../router.tsx";
import { useBackToTerminal } from "./back-to-terminal.ts";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const roots: Root[] = [];

afterEach(() => {
  for (const root of roots.splice(0)) act(() => root.unmount());
  vi.useRealTimers();
  document.body.replaceChildren();
  window.history.replaceState(null, "", "/");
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
  return { view, fromTasks, back: () => way.back() };
}

describe("useBackToTerminal", () => {
  it("focuses the shell beside an agent that has no terminal of its own", () => {
    const { back } = drawBack();
    act(() => navigate({ name: "agent", id: wireId("agent", 1) }));
    const host = document.body.appendChild(document.createElement("div"));
    host.className = "terminal-host";
    const input = host.appendChild(document.createElement("textarea"));
    input.className = "xterm-helper-textarea";
    act(() => void back());
    expect(document.activeElement).toBe(input);
  });

  it("goes to the agent last shown while it is live, and stays put once it has ended", () => {
    const { view, fromTasks } = drawBack();
    const agent = wireId("agent", 1);
    act(() => navigate({ name: "agent", id: agent }));
    view("work.projects", rowsBody([[1, "lark"]]));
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
