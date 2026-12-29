// @vitest-environment happy-dom
import { act, createElement } from "react";
import { type Root, createRoot } from "react-dom/client";
import { afterEach, describe, expect, it } from "vitest";
import { fakeHost } from "../host/host.fixture.ts";
import { HostContext } from "../host/hooks.ts";
import { fakeSubjects, wireId } from "../subjects/subjects.fixture.ts";
import { EVERY, type Projects, ProjectsProvider, useProjectName, useProjects } from "./project.tsx";
import { type Groups, projectsBody, type Listed, NONE_ID, rowsBody } from "./projects.fixture.ts";
import { navigate } from "./router.tsx";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const roots: Root[] = [];
afterEach(() => {
  for (const root of roots.splice(0)) act(() => root.unmount());
  window.history.replaceState(null, "", "/");
});

/** A page of its own on `host`, which keeps what the person chose from one to the next. */
function open(host = fakeHost()) {
  const fake = fakeSubjects();
  const root = createRoot(document.createElement("div"));
  roots.push(root);
  const seen: Projects[] = [];
  let nameOf: ReturnType<typeof useProjectName> = String;
  const Probe = () => {
    seen.push(useProjects());
    nameOf = useProjectName();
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
    show: (...groups: Groups) => act(() => fake.view(1, projectsBody(groups))),
    showPinned: (pinned: readonly number[], ...groups: Groups) =>
      act(() => fake.view(1, projectsBody(groups, [], 0, pinned))),
    showCut: (...groups: Groups) => act(() => fake.view(1, projectsBody(groups, [], 1))),
    rows: (...projects: readonly Listed[]) => act(() => fake.view(2, rowsBody(projects))),
    failRows: () => act(() => fake.gone(2, "unknown_view")),
    pick: (name: string) =>
      act(() => {
        const page = seen.at(-1);
        const project = page?.projects.find((one) => one.name === name);
        if (project !== undefined) page?.pick(project);
      }),
    add: (n: number, name: string) =>
      act(() => seen.at(-1)?.add({ id: wireId("proj", n), name, folder: `/made/${name}` })),
    pickAll: () => act(() => seen.at(-1)?.pick(EVERY)),
    current: () => seen.at(-1)?.current?.name,
    shown: () => seen.at(-1)?.shown?.name,
    startsIn: () => seen.at(-1)?.startsIn?.name,
    all: () => seen.at(-1)?.all?.agents.map(({ name }) => name),
    projects: () => seen.at(-1)?.projects.map(({ name, agents }) => [name, agents.length]),
    named: (...labels: readonly (string | null)[]) => labels.map((label) => nameOf(label)),
    places: () => seen.at(-1)?.projects.map(({ name, place }) => [name, place]),
  };
}

const goTo = (n: number) => act(() => navigate({ name: "agent", id: wireId("agent", n) }));

/** Projects 1 and 2 of the person's order, and their agents. */
const ROWS = [
  [1, "lark"],
  [2, "fern"],
] as const;
const LARK = ["lark", [1, 2]] as const;
const FERN = ["fern", [3]] as const;

describe("the projects", () => {
  it("are the person's and No project, in their order and numbered, with or without agents", () => {
    const { show, rows, places, projects } = open();
    show(["", [4]], FERN, LARK);
    rows([1, "lark"], "none", [3, "willow"], [2, "fern"]);
    expect([places(), projects()]).toEqual([
      [
        ["lark", 1],
        ["No project", 2],
        ["willow", 3],
        ["fern", 4],
      ],
      [
        ["lark", 2],
        ["No project", 1],
        ["willow", 0],
        ["fern", 1],
      ],
    ]);
  });

  it("hold an agent by its project's name in any case, and else under No project", () => {
    const { show, rows, projects } = open();
    show(["LARK", [1]], ["birch", [2]], ["", [3]], ["lark", [4]]);
    rows([1, "Lark"]);
    expect(projects()).toEqual([
      ["Lark", 2],
      ["No project", 2],
    ]);
  });

  it("are No project alone, with every agent, where they can't be read", () => {
    const { show, failRows, projects } = open();
    show(LARK, FERN);
    failRows();
    expect(projects()).toEqual([["No project", 3]]);
  });

  it("have one just made before the daemon lists it, once, and not after it is forgotten", () => {
    const { show, rows, add, current, projects } = open();
    show();
    rows([1, "lark"]);
    add(3, "willow");
    const names = () => projects()?.map(([name]) => name);
    const seen = [current(), names()];
    rows([1, "lark"], [3, "willow"]);
    seen.push(names());
    rows([1, "lark"]);
    const both = ["lark", "willow", "No project"];
    expect([...seen, names()]).toEqual(["willow", both, both, ["lark", "No project"]]);
  });

  it("have one just made last, once No project is moved from the end", () => {
    const { show, rows, add, places } = open();
    show();
    rows("none", [1, "lark"]);
    add(3, "willow");
    expect(places()?.at(-1)).toEqual(["willow", 3]);
  });
});

describe("the current project", () => {
  it("is, with none remembered, the first that has an agent, and stays it as the order changes", () => {
    const { show, rows, current } = open();
    show(LARK, FERN);
    const seen = [current()];
    rows([3, "willow"], [1, "lark"], [2, "fern"]);
    seen.push(current());
    rows([2, "fern"], [3, "willow"], [1, "lark"]);
    seen.push(current());
    expect(seen).toEqual([undefined, "lark", "lark"]);
  });

  it("becomes that of a live agent as it is opened, and stays it on a page of none", () => {
    const { show, rows, current } = open();
    rows(...ROWS);
    show(LARK, FERN);
    goTo(3);
    const opened = current();
    act(() => navigate({ name: "tasks" }));
    expect([opened, current()]).toEqual(["fern", "fern"]);
  });

  it("stays the one picked while an agent of another is open, until an agent is opened again", () => {
    const { show, rows, pick, current } = open();
    rows(...ROWS);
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
    const { show, rows, current } = open();
    rows(...ROWS);
    show(LARK);
    goTo(3);
    const before = current();
    show(LARK, FERN);
    expect([before, current()]).toEqual(["lark", "fern"]);
  });

  it("stays the one picked before the agent open was listed", () => {
    const { show, rows, pick, current } = open();
    rows(...ROWS, [3, "wren"]);
    show(LARK, ["wren", [4]]);
    goTo(3);
    pick("wren");
    show(LARK, ["wren", [4]], FERN);
    expect(current()).toBe("wren");
  });

  it("is listed with no agents once its last one ends", () => {
    const { show, rows, pick, current, projects } = open();
    rows(...ROWS);
    show(LARK, FERN);
    pick("fern");
    show(LARK);
    expect([current(), projects()]).toEqual([
      "fern",
      [
        ["lark", 2],
        ["fern", 0],
        ["No project", 0],
      ],
    ]);
  });

  it("is the one this device had last, with agents or none, and else the first with an agent", () => {
    const first = open();
    first.rows(...ROWS);
    first.show(LARK, FERN);
    first.pick("fern");
    const again = open(first.host);
    again.rows(...ROWS);
    again.show(LARK);
    const seen = again.current();
    const forgotten = open(first.host);
    forgotten.rows([3, "willow"], [1, "lark"]);
    forgotten.show(LARK);
    expect([seen, forgotten.current()]).toEqual(["fern", "lark"]);
  });

  it("is still the one this device had last once the projects can be read again", () => {
    const first = open();
    first.rows(...ROWS);
    first.show(LARK, FERN);
    first.pick("fern");
    const failed = open(first.host);
    failed.show(LARK, FERN);
    failed.failRows();
    const again = open(first.host);
    again.show(LARK, FERN);
    again.rows(...ROWS);
    expect([failed.current(), again.current()]).toEqual(["No project", "fern"]);
  });

  it("names a label as its project is written, and one that is no project as none", () => {
    const { show, rows, named } = open();
    show(LARK, FERN);
    const unread = named("LARK", "birch", "", null);
    rows(...ROWS);
    expect([unread, named("LARK", "birch", "", null)]).toEqual([
      ["LARK", "birch", null, null],
      ["lark", null, null, null],
    ]);
  });

  it("is kept on the device by its id alone", () => {
    const { host, show, rows } = open();
    show(LARK, FERN);
    rows(...ROWS);
    expect([...host.stored]).toEqual([["bazhen.project", wireId("proj", 1)]]);
  });

  it("can be No project, which the device keeps by the id it has in every daemon", () => {
    const { host, show, rows, current } = open();
    show(["", [1]]);
    rows(...ROWS);
    expect([current(), host.stored.get("bazhen.project")]).toEqual(["No project", NONE_ID]);
  });

  it("is the first project where no agent has run", () => {
    const { show, rows, current } = open();
    show();
    const before = current();
    rows([1, "aspen"], [2, "willow"]);
    expect([before, current()]).toEqual([undefined, "aspen"]);
  });

  it("stays the one made as its first agent starts", () => {
    const { host, show, rows, add, current } = open();
    show(LARK);
    rows([1, "lark"]);
    add(3, "willow");
    show(LARK, ["willow", [5]]);
    const seen = [current()];
    rows([1, "lark"], [3, "willow"]);
    expect([...seen, current(), host.stored.get("bazhen.project")]).toEqual([
      "willow",
      "willow",
      wireId("proj", 3),
    ]);
  });
});

describe("all projects", () => {
  it("are offered once there is more than one, with every agent in the projects' order", () => {
    const { show, rows, all } = open();
    show(FERN, ["", [4]], LARK);
    rows("none");
    const alone = all();
    rows(...ROWS);
    expect([alone, all()]).toEqual([undefined, ["agent-1", "agent-2", "agent-3", "agent-4"]]);
  });

  it("have the pinned agents of every project before the rest, each part in the projects' order", () => {
    const { showPinned, rows, all, projects } = open();
    showPinned([2, 3, 5], ["fern", [4, 5]], ["", [3]], ["lark", [1, 2]]);
    rows(...ROWS);
    expect([all(), projects()]).toEqual([
      ["agent-2", "agent-5", "agent-3", "agent-1", "agent-4"],
      [
        ["lark", 2],
        ["fern", 2],
        ["No project", 1],
      ],
    ]);
  });

  it("stay shown as an agent of any project is opened, with none of them current", () => {
    const { show, rows, pickAll, shown, current } = open();
    show(LARK, FERN);
    rows(...ROWS);
    pickAll();
    const seen = [[shown(), current()]];
    for (const n of [3, 1]) {
      goTo(n);
      seen.push([shown(), current()]);
    }
    const all = ["All projects", undefined];
    expect(seen).toEqual([all, all, all]);
  });

  it("give way to a project picked, which an agent already open doesn't change", () => {
    const { show, rows, pick, pickAll, shown } = open();
    show(LARK, FERN);
    rows(...ROWS);
    pickAll();
    goTo(3);
    pick("lark");
    expect(shown()).toBe("lark");
  });

  it("are kept on the device, also over a time the projects can't be read", () => {
    const first = open();
    first.show(LARK, FERN);
    first.rows(...ROWS);
    first.pickAll();
    const failed = open(first.host);
    failed.show(LARK, FERN);
    failed.failRows();
    const again = open(first.host);
    again.show(LARK, FERN);
    again.rows(...ROWS);
    expect([first.host.stored.get("bazhen.project"), failed.shown(), again.shown()]).toEqual([
      "all",
      "No project",
      "All projects",
    ]);
  });

  it("have a new agent or shell start in the project of the agent open, and in none on other pages", () => {
    const { show, rows, pick, pickAll, startsIn } = open();
    show(LARK, FERN);
    rows(...ROWS);
    pickAll();
    goTo(3);
    const seen = [startsIn()];
    act(() => navigate({ name: "tasks" }));
    seen.push(startsIn());
    pick("lark");
    expect([...seen, startsIn()]).toEqual(["fern", undefined, "lark"]);
  });

  it("give way to a project just made, whose first agent is to be started", () => {
    const { show, rows, pickAll, add, shown } = open();
    show(LARK);
    rows([1, "lark"]);
    pickAll();
    add(3, "willow");
    expect(shown()).toBe("willow");
  });
});
