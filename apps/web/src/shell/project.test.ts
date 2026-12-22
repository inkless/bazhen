// @vitest-environment happy-dom
import { act, createElement } from "react";
import { type Root, createRoot } from "react-dom/client";
import { afterEach, describe, expect, it } from "vitest";
import { fakeHost } from "../host/host.fixture.ts";
import { HostContext } from "../host/hooks.ts";
import { fakeSubjects, wireId } from "../subjects/subjects.fixture.ts";
import { type Projects, ProjectsProvider, useProjects } from "./project.tsx";
import { navigate } from "./router.tsx";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const roots: Root[] = [];
afterEach(() => {
  for (const root of roots.splice(0)) act(() => root.unmount());
  window.history.replaceState(null, "", "/");
});

const agent = (n: number, project: string) => ({
  id: wireId("agent", n),
  label: `${project}-${n}`,
  name: `${project}-${n}`,
  project,
  harness: "claude-code",
  state: "running",
  activity: "working",
  needsYou: false,
  shells: { total: 0, busy: 0 },
  startOverdueAt: null,
  headline: null,
  stateChangedAt: "2026-12-20T10:00:00.000Z",
  contextUsedPercent: null,
  role: null,
});

type Groups = readonly (readonly [project: string, agents: readonly number[]])[];

/** The fleet view with these projects, in this order, and the agents of each by number. */
const fleet = (groups: Groups) => ({
  fields: { liveCount: groups.flatMap(([, ns]) => ns).length, endedCount: 0 },
  lists: {
    groups: groups.map(([project, ns]) => ({
      id: `grp_${project}`,
      environmentId: wireId("env", 1),
      project,
      agentIds: ns.map((n) => wireId("agent", n)),
    })),
    agents: groups.flatMap(([project, ns]) => ns.map((n) => agent(n, project))),
    ended: [],
  },
});

/** A page of its own on `host`, which keeps what the person chose from one to the next. */
function open(host = fakeHost()) {
  const fake = fakeSubjects();
  const root = createRoot(document.createElement("div"));
  roots.push(root);
  const seen: Projects[] = [];
  const Probe = () => {
    seen.push(useProjects());
    return null;
  };
  act(() =>
    root.render(
      createElement(
        HostContext,
        { value: host.host },
        createElement(
          fake.Provide,
          null,
          createElement(ProjectsProvider, null, createElement(Probe)),
        ),
      ),
    ),
  );
  return {
    host,
    show: (...groups: Groups) => act(() => fake.view(1, fleet(groups))),
    pick: (project: string) => act(() => seen.at(-1)?.pick(`grp_${project}`)),
    current: () => seen.at(-1)?.current?.name,
    projects: () => seen.at(-1)?.projects.map(({ name, agents }) => [name, agents.length]),
  };
}

const goTo = (n: number) => act(() => navigate({ name: "agent", id: wireId("agent", n) }));

const LARK = ["lark", [1, 2]] as const;
const FERN = ["fern", [3]] as const;

describe("the current project", () => {
  it("is the fleet's first, and stays it as the fleet's order changes", () => {
    const { show, current } = open();
    const seen = [current()];
    show(LARK, FERN);
    seen.push(current());
    show(FERN, LARK);
    seen.push(current());
    expect(seen).toEqual([undefined, "lark", "lark"]);
  });

  it("becomes that of a live agent as it is opened, and stays it on a page of none", () => {
    const { show, current } = open();
    show(LARK, FERN);
    goTo(3);
    const opened = current();
    act(() => navigate({ name: "tasks" }));
    expect([opened, current()]).toEqual(["fern", "fern"]);
  });

  it("stays the one picked while an agent of another is open, until an agent is opened again", () => {
    const { show, pick, current } = open();
    show(LARK, FERN);
    goTo(3);
    pick("lark");
    show(FERN, LARK);
    const picked = current();
    act(() => navigate({ name: "tasks" }));
    goTo(3);
    expect([picked, current()]).toEqual(["lark", "fern"]);
  });

  it("becomes that of an agent that is listed only after its page opened", () => {
    const { show, current } = open();
    show(LARK);
    goTo(3);
    const before = current();
    show(LARK, FERN);
    expect([before, current()]).toEqual(["lark", "fern"]);
  });

  it("stays the one picked before the agent open was listed", () => {
    const { show, pick, current } = open();
    show(LARK, ["wren", [4]]);
    goTo(3);
    pick("wren");
    show(LARK, ["wren", [4]], FERN);
    expect(current()).toBe("wren");
  });

  it("is listed with no agents once its last one ends", () => {
    const { show, pick, current, projects } = open();
    show(LARK, FERN);
    pick("fern");
    show(LARK);
    expect([current(), projects()]).toEqual([
      "fern",
      [
        ["lark", 2],
        ["fern", 0],
      ],
    ]);
  });

  it("is the one this device had last, if it still has agents, and else the fleet's first", () => {
    const first = open();
    first.show(LARK, FERN);
    first.pick("fern");
    const again = open(first.host);
    again.show(LARK, FERN);
    const gone = open(first.host);
    gone.show(LARK);
    expect([again.current(), gone.current()]).toEqual(["fern", "lark"]);
  });

  it("is kept on the device by its id alone", () => {
    const { host, show } = open();
    show(LARK, FERN);
    expect([...host.stored]).toEqual([["bazhen.project", "grp_lark"]]);
  });

  it("reads No project where a launch gave none", () => {
    const { show, current } = open();
    show(["", [1]]);
    expect(current()).toBe("No project");
  });
});
