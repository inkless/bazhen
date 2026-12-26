// @vitest-environment happy-dom
import { act, createElement } from "react";
import { type Root, createRoot } from "react-dom/client";
import { afterEach, describe, expect, it } from "vitest";
import type { Project } from "../../shell/project.tsx";
import { aProject, noProject } from "../../shell/projects.fixture.ts";
import { useProjectChoice } from "./project-choice.ts";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const roots: Root[] = [];
afterEach(() => {
  for (const root of roots.splice(0)) act(() => root.unmount());
});

/** The choice as last drawn, which opens on `first`. */
function choosing(first: Project | undefined) {
  const seen: ReturnType<typeof useProjectChoice>[] = [];
  const Probe = () => {
    seen.push(useProjectChoice(first));
    return null;
  };
  const root = createRoot(document.createElement("div"));
  roots.push(root);
  act(() => root.render(createElement(Probe)));
  const said = () => {
    const { isNone, project, folder } = seen.at(-1) ?? {};
    return [isNone, project, folder];
  };
  return { said, now: () => seen.at(-1) };
}

const IN_NONE = [true, { none: true }, undefined];

describe("useProjectChoice", () => {
  it("starts in a project by its name, in its folder, and in none by asking for none", () => {
    const { said, now } = choosing(aProject("lark"));
    const seen = [said()];
    act(() => now()?.choose(noProject()));
    expect([...seen, said()]).toEqual([[false, "lark", "/made/lark"], IN_NONE]);
  });

  it("asks for none where it has no project to open on", () => {
    expect(choosing(undefined).said()).toEqual(IN_NONE);
  });

  it("gives a project's folder up for another, until a project is chosen again", () => {
    const { said, now } = choosing(aProject("lark"));
    act(() => now()?.forgetFolder());
    const seen = [said()];
    act(() => now()?.choose(aProject("fern")));
    expect([...seen, said()]).toEqual([
      [false, "lark", undefined],
      [false, "fern", "/made/fern"],
    ]);
  });
});
