// @vitest-environment happy-dom
import { act, createElement } from "react";
import { type Root, createRoot } from "react-dom/client";
import { afterEach, describe, expect, it, vi } from "vitest";
import { fakeHost } from "../../host/host.fixture.ts";
import { HostContext } from "../../host/hooks.ts";
import { NewProjectContext, type ProjectStart } from "../../shell/new-project.ts";
import { ProjectsProvider } from "../../shell/project.tsx";
import { type Groups, projectsBody, type Saved, savedBody } from "../../shell/projects.fixture.ts";
import { fakeSubjects, wireId } from "../../subjects/subjects.fixture.ts";
import { ProjectOrder } from "./ProjectOrder.tsx";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const roots: Root[] = [];
afterEach(() => {
  for (const root of roots.splice(0)) act(() => root.unmount());
  document.body.replaceChildren();
  vi.restoreAllMocks();
});

const LARK: Saved = [1, "lark"];
const FERN: Saved = [2, "fern"];
const WREN: Saved = [3, "wren"];
const DONE = { projectId: wireId("proj", 1), name: "", folder: "", eventIds: [1] };

/** Answers each move with the next of `answers`, and anything else as done. */
const answering =
  (...answers: unknown[]) =>
  (path: string) =>
    path.endsWith("/move") ? answers.shift() : DONE;

/** The part of Settings over `saved` and the agents of `groups`, each action answered by `answer`. */
function open(
  saved: readonly Saved[],
  groups: Groups = [],
  answer: (path: string) => unknown = () => DONE,
) {
  const fake = fakeSubjects(answer);
  const root = createRoot(document.body.appendChild(document.createElement("div")));
  roots.push(root);
  const starts: (ProjectStart | undefined)[] = [];
  const asks = { value: (start?: ProjectStart) => void starts.push(start) };
  const part = createElement(NewProjectContext, asks, createElement(ProjectOrder));
  const page = createElement(fake.Provide, null, createElement(ProjectsProvider, null, part));
  act(() => root.render(createElement(HostContext, { value: fakeHost().host }, page)));
  const show = (...now: readonly Saved[]) => {
    const asked = fake.sent.filter((s) => s.type === "open");
    for (const { sub, view } of asked) {
      act(() => fake.view(sub, view === "agents" ? projectsBody(groups) : savedBody(now)));
    }
  };
  show(...saved);
  const moves = () =>
    fake.sent.flatMap((s) => (s.type === "act" ? [[s.path.split("/")[3], s.body]] : []));
  const leave = () => act(() => root.render(null));
  return { show, moves, starts, leave };
}

const rows = () => [...document.querySelectorAll<HTMLElement>("ol > li")];
const names = () =>
  rows().map((row) => row.querySelector(".project-order-name")?.firstChild?.textContent);
const button = (label: string) =>
  document.querySelector<HTMLButtonElement>(`button[aria-label="${label}"]`);
const press = (label: string) =>
  act(async () => {
    button(label)?.focus();
    button(label)?.click();
  });
const focused = () => document.activeElement?.getAttribute("aria-label");
const said = (role: string) => document.querySelector(`[role=${role}]`)?.textContent;

/** Drags the handle of the row at `from`, each row 10 px tall, to `y`, and ends with `end`. */
function drag(from: number, y: number, end: "pointerup" | "pointercancel") {
  for (const [at, row] of rows().entries()) {
    vi.spyOn(row, "getBoundingClientRect").mockReturnValue(new DOMRect(0, at * 10, 100, 10));
  }
  const handle = rows()[from]?.querySelector<HTMLElement>(".project-order-handle");
  const point = (type: string, clientY: number) =>
    act(async () => {
      const init = { pointerId: 1, button: 0, clientY, bubbles: true, cancelable: true };
      handle?.dispatchEvent(new PointerEvent(type, init));
    });
  return (async () => {
    await point("pointerdown", from * 10 + 5);
    await point("pointermove", y);
    const landing = rows().map((row) => row.dataset.landing);
    await point(end, y);
    return landing;
  })();
}

describe("the projects in Settings", () => {
  it("moves one up or down at once, before the daemon's list says so, and keeps to it", async () => {
    const { show, moves } = open([LARK, FERN, WREN]);
    await press("Move wren up");
    await press("Move wren up");
    await press("Move lark down");
    const seen = names();
    show(WREN, FERN, LARK);
    expect([seen, names(), moves()]).toEqual([
      ["wren", "fern", "lark"],
      ["wren", "fern", "lark"],
      [
        [wireId("proj", 3), { before: wireId("proj", 2) }],
        [wireId("proj", 3), { before: wireId("proj", 1) }],
        [wireId("proj", 1), {}],
      ],
    ]);
  });

  it("follows another device's order once its own moves are done", async () => {
    const { show } = open([LARK, FERN, WREN]);
    await press("Move wren up");
    show(FERN, LARK, WREN);
    expect(names()).toEqual(["fern", "lark", "wren"]);
  });

  it("keeps focus on the project moved, on its other button at either end, and says its place", async () => {
    open([LARK, FERN, WREN]);
    await press("Move wren up");
    const seen = [focused(), said("status")];
    await press("Move wren up");
    seen.push(focused(), said("status"));
    expect(seen).toEqual(["Move wren up", "wren is 2 of 3.", "Move wren down", "wren is 1 of 3."]);
  });

  it("follows the project moved last, and never takes focus back from elsewhere", async () => {
    const { show } = open([LARK, FERN, WREN]);
    await press("Move lark down");
    await press("Move wren up");
    const seen = [focused()];
    show(WREN, FERN, LARK);
    seen.push(focused());
    button("Move fern up")?.focus();
    show(FERN, LARK, WREN);
    show(LARK, WREN, FERN);
    expect([...seen, focused()]).toEqual(["Move wren up", "Move wren down", "Move fern up"]);
  });

  it("puts one back that the daemon refused to move, and says why", async () => {
    const problem = { code: "not_found", message: "no such project" };
    const refuse = () => Promise.reject(Object.assign(new Error(problem.message), { problem }));
    open([LARK, FERN], [], refuse);
    await press("Move fern up");
    expect([names(), said("alert"), focused()]).toEqual([
      ["lark", "fern"],
      "fern wasn't moved: no such project",
      "Move fern up",
    ]);
  });

  it("no longer says why one wasn't moved once a later move of it is done", async () => {
    const first = Promise.withResolvers<unknown>();
    open([LARK, FERN, WREN], [], answering(first.promise, DONE));
    await press("Move wren up");
    await press("Move wren up");
    await act(async () => first.reject(new Error("the daemon is away")));
    expect([names(), said("alert")]).toEqual([["wren", "lark", "fern"], undefined]);
  });

  it("moves one dragged by its handle to where it is let go, shown as it goes", async () => {
    const { moves } = open([LARK, FERN, WREN]);
    const landing = await drag(0, 26, "pointerup");
    expect([landing, names(), moves()]).toEqual([
      [undefined, undefined, "after"],
      ["fern", "wren", "lark"],
      [[wireId("proj", 1), {}]],
    ]);
  });

  it("moves nothing for a drag given up, or let go where it began", async () => {
    const { moves } = open([LARK, FERN, WREN]);
    await drag(2, 2, "pointercancel");
    await drag(1, 14, "pointerup");
    expect([names(), moves()]).toEqual([["lark", "fern", "wren"], []]);
  });

  it("offers to add each name agents run under that is no project, and never agents of none", async () => {
    const { starts } = open(
      [LARK],
      [
        ["", [4]],
        ["birch", [2]],
        ["lark", [1]],
      ],
    );
    const offered = [...document.querySelectorAll("ul button")].map((b) =>
      b.getAttribute("aria-label"),
    );
    await press("Add birch");
    expect([offered, starts]).toEqual([["Add birch"], [{ name: "birch" }]]);
  });

  it("opens no form once Settings is left before the folder is read", async () => {
    const read = Promise.withResolvers<unknown>();
    const { starts, leave } = open([], [["birch", [2]]], () => read.promise);
    await press("Add birch");
    leave();
    await act(async () => read.reject(new Error("the daemon is away")));
    expect(starts).toEqual([]);
  });

  it("draws nothing with neither a project nor an agent", () => {
    open([]);
    expect(document.querySelector("section")).toBeNull();
  });
});
