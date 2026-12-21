// @vitest-environment happy-dom
import { act, createElement } from "react";
import { type Root, createRoot } from "react-dom/client";
import { afterEach, describe, expect, it } from "vitest";
import { fakeSubjects } from "../subjects/subjects.fixture.ts";
import { navigate } from "./router.tsx";
import type { Route } from "./routes.ts";
import { type Screens, Shell } from "./Shell.tsx";

/** A screen naming the route it was given, params and all. */
const named = (route: Route) => JSON.stringify(route);
const SCREENS: Screens = {
  "needs-you": named,
  agent: named,
  shell: named,
  tasks: named,
  task: named,
  settings: named,
};

const roots: Root[] = [];
afterEach(() => {
  for (const root of roots.splice(0)) act(() => root.unmount());
  document.body.replaceChildren();
});

/** The shell at `path`, over fake stores, drawn into the document. */
function openShell(path: string) {
  window.history.replaceState(null, "", path);
  const entries = window.history.length;
  const container = document.body.appendChild(document.createElement("div"));
  const root = createRoot(container);
  roots.push(root);
  const { Provide } = fakeSubjects();
  act(() => root.render(createElement(Provide, null, createElement(Shell, { screens: SCREENS }))));
  const centre = () => container.querySelector("main")?.textContent ?? "";
  return { centre, entries, container };
}

describe("the shell", () => {
  it("opens on Needs you in place of /, adding no history entry", () => {
    const { entries, container } = openShell("/");
    const current = container.querySelector('nav a[aria-current="page"]');
    expect([
      window.location.pathname,
      window.history.length - entries,
      current?.textContent,
    ]).toEqual(["/needs-you", 0, expect.stringContaining("Needs you")]);
  });

  it("writes a path in its route's own spelling", () => {
    openShell("/tasks/");
    expect(window.location.pathname).toBe("/tasks");
  });

  it("says when no screen is at a path no route takes", () => {
    const { centre } = openShell("/nowhere");
    expect([window.location.pathname, centre()]).toEqual([
      "/nowhere",
      expect.stringContaining("Nothing is at this address."),
    ]);
  });

  it("hands the centre's screen the route the page is at", () => {
    const { centre } = openShell("/agents/a%201");
    const shown = [centre()];
    act(() => navigate({ name: "settings" }));
    shown.push(centre());
    expect(shown.map((text) => JSON.parse(text))).toEqual([
      { name: "agent", id: "a 1" },
      { name: "settings" },
    ]);
  });
});
