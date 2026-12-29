// @vitest-environment happy-dom
import type { ViewBody } from "@bazhen/protocol/web";
import { act, createElement } from "react";
import { type Root, createRoot } from "react-dom/client";
import { afterEach, describe, expect, it } from "vitest";
import type { ProgramRow } from "../subjects/programs.ts";
import { programRow, programsBody } from "../subjects/programs.fixture.ts";
import { pluginRow, pluginsBody } from "../subjects/plugins.fixture.ts";
import { fakeSubjects } from "../subjects/subjects.fixture.ts";
import { SettingsLink } from "./IconLink.tsx";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const roots: Root[] = [];
afterEach(() => {
  for (const root of roots.splice(0)) act(() => root.unmount());
  document.body.replaceChildren();
});

/** What the way to Settings says now, and whether it is marked. */
const now = () => [
  document.querySelector("a")?.textContent,
  document.querySelector(".bz-shell-icon-dot") !== null,
];

/** `now` before the daemon answers, then as it serves each list. */
function seen(...served: readonly (readonly ProgramRow[])[]) {
  const fake = fakeSubjects();
  const root = createRoot(document.body.appendChild(document.createElement("div")));
  roots.push(root);
  act(() => root.render(createElement(fake.Provide, null, createElement(SettingsLink))));
  const before = now();
  const after = served.map((programs) => {
    act(() => fake.view(1, programsBody(programs)));
    return now();
  });
  return [before, ...after];
}

const PLAIN = ["Settings", false];
const MARKED = ["Settings, a program waits to be confirmed", true];

/** How the way to Settings is marked on the page at `path`. */
function markedAt(path: string) {
  window.history.replaceState(null, "", path);
  seen();
  return [...document.querySelectorAll("a")].at(-1)?.getAttribute("aria-current");
}

describe("the way to Settings", () => {
  it("is marked current on the pages that open from there, and not elsewhere", () => {
    expect(
      ["/settings", "/settings/plugins", "/presets", "/presets/lead", "/spending", "/tasks"].map(
        markedAt,
      ),
    ).toEqual(["page", "true", "true", "true", "true", null]);
  });

  it("is marked, with no count, while programs wait to be confirmed", () => {
    const [one, two] = [programRow(), programRow({ id: "page-me", state: "changed" })];
    expect(seen([one, two], [one], [])).toEqual([PLAIN, MARKED, MARKED, PLAIN]);
  });

  it("is marked while a plugin waits to be confirmed", async () => {
    const answers = new Map<string, { body: ViewBody }>([
      ["plugins", { body: pluginsBody([pluginRow()]) }],
      ["programs", { body: programsBody([]) }],
    ]);
    const fake = fakeSubjects(undefined, ({ view }) => answers.get(view));
    const root = createRoot(document.body.appendChild(document.createElement("div")));
    roots.push(root);
    await act(async () =>
      root.render(createElement(fake.Provide, null, createElement(SettingsLink))),
    );
    expect(now()).toEqual(["Settings, a plugin waits to be confirmed", true]);
  });

  it("isn't marked for a program that waits for nothing", () => {
    const states = ["confirmed", "stopped", "unusable", "unnamed"] as const;
    expect(seen(states.map((state) => programRow({ id: state, state })))).toEqual([PLAIN, PLAIN]);
  });
});
