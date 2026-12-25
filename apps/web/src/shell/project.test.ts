// @vitest-environment happy-dom
import { act, createElement } from "react";
import { type Root, createRoot } from "react-dom/client";
import { afterEach, describe, expect, it } from "vitest";
import { fakeHost } from "../host/host.fixture.ts";
import { HostContext } from "../host/hooks.ts";
import { fakeSubjects, wireId } from "../subjects/subjects.fixture.ts";
import { type Projects, ProjectsProvider, useProjects } from "./project.tsx";
import { type Groups, projectsBody, type Saved, savedBody } from "./projects.fixture.ts";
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
    show: (...groups: Groups) => act(() => fake.view(1, projectsBody(groups))),
    showCut: (...groups: Groups) => act(() => fake.view(1, projectsBody(groups, [], 1))),
    saved: (...projects: readonly Saved[]) => act(() => fake.view(2, savedBody(projects))),
    pick: (name: string, id = `grp_${name}`) => act(() => seen.at(-1)?.pick({ id, name })),
    add: (n: number, name: string) =>
      act(() => seen.at(-1)?.add({ id: wireId("proj", n), name, folder: `/saved/${name}` })),
    folders: () => seen.at(-1)?.saved.map(({ folder }) => folder),
    current: () => seen.at(-1)?.current?.name,
    projects: () => seen.at(-1)?.projects.map(({ name, agents }) => [name, agents.length]),
    places: () => seen.at(-1)?.projects.map(({ name, place }) => [name, place]),
    ids: () => seen.at(-1)?.projects.map(({ id }) => id),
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
    gone.saved();
    expect([again.current(), gone.current()]).toEqual(["fern", "lark"]);
  });

  it("is not kept in place of one that may be among agents not read, until it is picked", () => {
    const first = open();
    first.show(LARK, FERN);
    first.pick("fern");
    const { host, showCut, saved, pick, current } = open(first.host);
    showCut(LARK);
    saved();
    const seen = [current(), host.stored.get("bazhen.project")];
    pick("lark");
    expect([...seen, host.stored.get("bazhen.project")]).toEqual(["lark", "grp_fern", "grp_lark"]);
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

  it("can be one saved that has no agents, which keeps its place among those saved", () => {
    const { show, saved, pick, current, projects } = open();
    show(LARK, FERN);
    saved([1, "aspen", "grp_aspen"], [2, "lark", "grp_lark"], [3, "willow"]);
    pick("aspen");
    expect([current(), projects()]).toEqual([
      "aspen",
      [
        ["aspen", 0],
        ["lark", 2],
        ["willow", 0],
        ["fern", 1],
      ],
    ]);
  });

  it("is listed with those saved in the person's order and numbered, then other names, then none", () => {
    const { show, saved, places } = open();
    show(["", [4]], ["birch", [5]], FERN, LARK);
    saved([2, "lark", "grp_lark"], [3, "willow"], [1, "fern", "grp_fern"]);
    expect(places()).toEqual([
      ["lark", 1],
      ["willow", 2],
      ["fern", 3],
      ["birch", undefined],
      ["No project", undefined],
    ]);
  });

  it("is, with none remembered, the first in the person's order that has an agent", () => {
    const { show, saved, current, host } = open();
    show(FERN, LARK);
    const before = current();
    saved([3, "willow"], [2, "lark", "grp_lark"], [1, "fern", "grp_fern"]);
    expect([before, current(), host.stored.get("bazhen.project")]).toEqual([
      "fern",
      "lark",
      "grp_lark",
    ]);
  });

  it("stays the one picked before the saved ones were read", () => {
    const { show, saved, pick, current } = open();
    show(FERN, LARK);
    pick("fern");
    saved([2, "lark", "grp_lark"], [1, "fern", "grp_fern"]);
    expect(current()).toBe("fern");
  });

  it("is the first saved where no agent has run", () => {
    const { show, saved, current } = open();
    show();
    const before = current();
    saved([1, "aspen"], [2, "willow"]);
    expect([before, current()]).toEqual([undefined, "aspen"]);
  });

  it("is one just saved before the list has it, and is listed once from then on", () => {
    const { show, saved, pick, current, projects } = open();
    show(LARK);
    pick("willow", wireId("proj", 3));
    const seen = [current(), projects()];
    saved([3, "willow"]);
    seen.push(current(), projects());
    const lark = ["lark", 2];
    const willow = ["willow", 0];
    expect(seen).toEqual(["willow", [lark, willow], "willow", [willow, lark]]);
  });

  it("is one just saved, among those saved before the daemon lists it and until it is forgotten", () => {
    const { show, saved, add, current, folders } = open();
    show(LARK);
    saved([1, "lark"]);
    add(3, "willow");
    const seen = [current(), folders()];
    saved([1, "lark"], [3, "willow", "grp_willow"]);
    seen.push(folders());
    saved([1, "lark"]);
    const both = ["/saved/lark", "/saved/willow"];
    expect([...seen, folders()]).toEqual(["willow", both, both, ["/saved/lark"]]);
  });

  it("is listed once where the fleet cuts the name it is saved under", () => {
    const { show, saved, projects } = open();
    show(LARK);
    saved([1, "lark, whole", "grp_lark"]);
    expect(projects()).toEqual([["lark", 2]]);
  });

  it("stays the one saved as its first agent starts, whichever of the two lists says so first", () => {
    const { host, show, saved, pick, current, ids } = open();
    show(LARK);
    saved([3, "willow"]);
    pick("willow", wireId("proj", 3));
    const kept = host.stored.get("bazhen.project");
    show(LARK, ["willow", [5]]);
    const seen = [current(), ids()];
    saved([3, "willow", "grp_willow"]);
    seen.push(current(), ids());
    const listed = ["grp_willow", "grp_lark"];
    expect([kept, ...seen, host.stored.get("bazhen.project")]).toEqual([
      wireId("proj", 3),
      "willow",
      listed,
      "willow",
      listed,
      "grp_willow",
    ]);
  });

  it("waits for the saved ones where the one this device had last has no agents", () => {
    const first = open();
    first.show(LARK);
    first.saved([3, "willow"]);
    first.pick("willow", wireId("proj", 3));
    const { show, saved, current } = open(first.host);
    show(LARK);
    const before = current();
    saved([3, "willow", "grp_willow"]);
    expect([before, current()]).toEqual([undefined, "willow"]);
  });
});
