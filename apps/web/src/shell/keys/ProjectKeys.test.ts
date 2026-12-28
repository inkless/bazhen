// @vitest-environment happy-dom
import { act, createElement } from "react";
import { type Root, createRoot } from "react-dom/client";
import { afterEach, describe, expect, it } from "vitest";
import { fakeHost } from "../../host/host.fixture.ts";
import { HostContext } from "../../host/hooks.ts";
import { fakeSubjects, wireId } from "../../subjects/subjects.fixture.ts";
import { type Projects, ProjectsProvider, useProjects } from "../project.tsx";
import { projectsBody, rowsBody } from "../projects.fixture.ts";
import { navigate } from "../router.tsx";
import { AppKeysProvider } from "./AppKeys.tsx";
import { NOTHING_SERVED } from "./bindings.ts";
import { ProjectKeys } from "./ProjectKeys.tsx";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const roots: Root[] = [];
afterEach(() => {
  for (const root of roots.splice(0)) act(() => root.unmount());
  window.history.replaceState(null, "", "/");
});

/** The keys over fern, willow with no agents, lark and No project, in that order. */
function open(app: { id: string; chords: string[] }[] = [], isSwitching = false) {
  let ended = 0;
  act(() => navigate({ name: "agent", id: wireId("agent", 1) }));
  const fake = fakeSubjects();
  const root = createRoot(document.createElement("div"));
  roots.push(root);
  const seen: Projects[] = [];
  const Probe = () => {
    seen.push(useProjects());
    return null;
  };
  const keys = createElement(ProjectKeys, {
    opensAgent: true,
    isSwitching,
    endSwitching: () => {
      ended++;
    },
  });
  const projects = createElement(ProjectsProvider, null, keys, createElement(Probe));
  const served = createElement(
    AppKeysProvider,
    { served: { ...NOTHING_SERVED, app } },
    createElement(fake.Provide, null, projects),
  );
  act(() => root.render(createElement(HostContext, { value: fakeHost().host }, served)));
  act(() =>
    fake.view(
      1,
      projectsBody([
        ["", [4]],
        ["fern", [3]],
        ["lark", [1, 2]],
      ]),
    ),
  );
  act(() =>
    fake.view(
      2,
      rowsBody([
        [1, "fern"],
        [2, "willow"],
        [3, "lark"],
      ]),
    ),
  );
  const press = (digit: number, modifiers = { ctrlKey: true, shiftKey: true }) => {
    const init = { code: `Digit${digit}`, key: String(digit), cancelable: true, ...modifiers };
    const event = new KeyboardEvent("keydown", init);
    act(() => void window.dispatchEvent(event));
    return [event.defaultPrevented, seen.at(-1)?.shown?.name, window.location.pathname];
  };
  return Object.assign(press, { ended: () => ended });
}

const ALT = { ctrlKey: false, shiftKey: false, altKey: true };

const at = (n: number) => `/agents/${wireId("agent", n)}`;

describe("ProjectKeys", () => {
  it("switches to the project at the key's place, No project among them, as picking it does", () => {
    const press = open();
    expect([press(1), press(4), press(3)]).toEqual([
      [true, "fern", at(3)],
      [true, "No project", at(4)],
      [true, "lark", at(1)],
    ]);
  });

  it("switches to one with no agents, leaving the page as it is", () => {
    expect(open()(2)).toEqual([true, "willow", at(1)]);
  });

  it("shows all projects at 0, on the page as it is, and a project again at its place", () => {
    const press = open();
    expect([press(0), press(3), press(0), press(1)]).toEqual([
      [true, "All projects", at(1)],
      [true, "lark", at(1)],
      [true, "All projects", at(1)],
      [true, "fern", at(3)],
    ]);
  });

  it("does nothing at a place no project has, and keeps the key from the browser", () => {
    expect(open()(5)).toEqual([true, "lark", at(1)]);
  });

  it("answers the key config.toml gives a place in place of its own", () => {
    const press = open([{ id: "project.1", chords: ["alt+7"] }]);
    const own = press(1);
    expect([own, press(7, ALT)]).toEqual([
      [false, "lark", at(1)],
      [true, "fern", at(3)],
    ]);
  });

  it("answers behind the switcher's dialog, which it closes, and behind no other modal", () => {
    const root = document.body.appendChild(document.createElement("div"));
    root.id = "root";
    root.inert = true;
    const behind = open();
    const seen = behind(1);
    act(() => roots.pop()?.unmount());
    const inSwitcher = open([], true);
    const answered = inSwitcher(1);
    const ended = inSwitcher.ended();
    const none = inSwitcher(5);
    root.remove();
    expect([seen, behind.ended(), answered, ended, none, inSwitcher.ended()]).toEqual([
      [false, "lark", at(1)],
      0,
      [true, "fern", at(3)],
      1,
      [true, "fern", at(3)],
      1,
    ]);
  });
});
