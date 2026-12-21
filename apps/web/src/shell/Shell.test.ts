// @vitest-environment happy-dom
import { act, createElement } from "react";
import { type Root, createRoot } from "react-dom/client";
import { afterEach, describe, expect, it } from "vitest";
import { fakeSubjects } from "../subjects/subjects.fixture.ts";
import { navigate } from "./router.tsx";
import type { Route } from "./routes.ts";
import { type Screens, Shell } from "./Shell.tsx";

/** A screen naming the route it was given, params and all. */
const named = (route: Route) => createElement("output", null, JSON.stringify(route));
const SCREENS: Screens = {
  "needs-you": named,
  agent: named,
  shell: named,
  tasks: named,
  task: named,
  settings: named,
};

const roots: Root[] = [];

/** Sizes the window `width` by `height`, telling the page as a resize would. */
function resize(width: number, height: number) {
  Object.defineProperty(window, "innerWidth", { configurable: true, value: width });
  Object.defineProperty(window, "innerHeight", { configurable: true, value: height });
  window.dispatchEvent(new Event("resize"));
}

afterEach(() => {
  resize(1024, 768);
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
  /** What the centre shows: the screen's, or the shell's own not-found state. */
  const centre = () =>
    (container.querySelector("main output") ?? container.querySelector("main .empty-state"))
      ?.textContent ?? "";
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

/** The shell's landmarks and controls that show in `container`, by role and name. */
function regions(container: HTMLElement) {
  const found = (selector: string) =>
    [...container.querySelectorAll(selector)].map(
      (e) =>
        `${e.tagName.toLowerCase()}:${e.getAttribute("aria-label") ?? (e.tagName === "MAIN" ? "" : e.textContent)}`,
    );
  return found('nav, main, aside, [role="tablist"], [role="tab"], .bz-shell-bar button');
}

/** Clicks the button in `container` that `selector` finds and `text` names. */
function press(container: HTMLElement, selector: string, text: string) {
  const button = [...container.querySelectorAll<HTMLElement>(selector)].find(
    (element) => element.textContent === text,
  );
  button?.click();
}

describe("the shell's layout", () => {
  it("sets the rail, the centre and Details side by side when large", () => {
    resize(1280, 800);
    const { container } = openShell("/tasks");
    expect(regions(container)).toEqual(["nav:Rail", "main:", "aside:Details"]);
  });

  it("puts Details in a sheet, opened from the centre, when expanded", () => {
    resize(1000, 800);
    const { container } = openShell("/tasks");
    expect(regions(container)).toEqual(["nav:Rail", "main:", "button:Details"]);
  });

  it("puts the rail in a drawer, opened from a strip beside the centre, when medium", () => {
    resize(700, 800);
    const { container } = openShell("/tasks");
    const shown = [regions(container)];
    act(() => press(container, ".bz-shell-strip button", "Fleet"));
    shown.push(regions(document.body).filter((region) => region === "nav:Rail"));
    expect(shown).toEqual([["nav:Agents", "main:", "button:Details"], ["nav:Rail"]]);
  });

  it("hides large's Details from its panel, and shows it again from over the centre", () => {
    resize(1280, 800);
    const { container } = openShell("/tasks");
    act(() => press(container, ".bz-shell-details button", "Hide"));
    const shown = [regions(container)];
    act(() => press(container, ".bz-shell-bar button", "Details"));
    shown.push(regions(container));
    expect(shown).toEqual([
      ["nav:Rail", "main:", "button:Details"],
      ["nav:Rail", "main:", "aside:Details"],
    ]);
  });

  it("shows one region at a time under tabs when compact, the screen first, beside its tabs", () => {
    resize(390, 844);
    const { container, centre } = openShell("/tasks");
    expect([regions(container), centre()]).toEqual([
      ["div:Regions", "div:Needs you", "div:Fleet", "div:Tasks", "main:", "aside:Details"],
      expect.stringContaining('{"name":"tasks"}'),
    ]);
  });

  it("moves focus to what undoes hiding or showing large's Details, not to the page", () => {
    resize(1280, 800);
    const { container } = openShell("/tasks");
    act(() => press(container, ".bz-shell-details button", "Hide"));
    const focused = [document.activeElement?.textContent];
    act(() => press(container, ".bz-shell-bar button", "Details"));
    focused.push(document.activeElement?.textContent);
    expect(focused).toEqual(["Details", "Hide"]);
  });

  it("keeps large's Details hidden across a move and a change of class and back", () => {
    resize(1280, 800);
    const { container } = openShell("/tasks");
    act(() => press(container, ".bz-shell-details button", "Hide"));
    act(() => navigate({ name: "settings" }));
    act(() => resize(1000, 800));
    act(() => resize(1280, 800));
    expect(regions(container)).toEqual(["nav:Rail", "main:", "button:Details"]);
  });

  it("follows the window as it changes class", () => {
    resize(1280, 800);
    const { container } = openShell("/tasks");
    const seen = [regions(container).length];
    act(() => resize(390, 844));
    seen.push(regions(container).length);
    act(() => resize(1280, 400));
    seen.push(regions(container).length);
    expect(seen).toEqual([3, 6, 6]);
  });
});

describe("the shell's page", () => {
  it("takes the height the visual viewport shows, as a soft keyboard leaves it", () => {
    const shown = {
      height: 400,
      offsetTop: 0,
      scale: 1,
      addEventListener: () => undefined,
      removeEventListener: () => undefined,
    };
    resize(390, 844);
    Object.defineProperty(window, "visualViewport", { configurable: true, value: shown });
    try {
      openShell("/tasks");
      const root = document.documentElement;
      expect([
        root.style.getPropertyValue("--app-height"),
        root.hasAttribute("data-keyboard"),
      ]).toEqual(["400px", true]);
    } finally {
      Object.defineProperty(window, "visualViewport", { configurable: true, value: null });
    }
  });
});
