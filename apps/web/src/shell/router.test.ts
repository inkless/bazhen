// @vitest-environment happy-dom
import { act, createElement } from "react";
import { type Root, createRoot } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it } from "vitest";
import {
  LinksTaken,
  navigate,
  navigateInstead,
  navigateWithin,
  RouteLink,
  useCameFrom,
  useMove,
  useRoute,
} from "./router.tsx";
import type { Route } from "./routes.ts";

const roots: Root[] = [];
beforeEach(() => window.history.replaceState(null, "", "/"));
afterEach(() => {
  for (const root of roots.splice(0)) act(() => root.unmount());
  document.body.replaceChildren();
});

/** Renders a component that records each route it reads into `seen`. */
function watchRoute() {
  const seen: (Route | undefined)[] = [];
  function Reader() {
    seen.push(useRoute());
    return null;
  }
  const root = createRoot(document.createElement("div"));
  roots.push(root);
  act(() => root.render(createElement(Reader)));
  return seen;
}

/** Renders a link to `to` into the document, and answers it. */
function renderLink(to: Route, take: (to: Route) => boolean = () => false): HTMLAnchorElement {
  const host = document.body.appendChild(document.createElement("div"));
  const root = createRoot(host);
  roots.push(root);
  act(() =>
    root.render(createElement(LinksTaken, { value: take }, createElement(RouteLink, { to }, "Go"))),
  );
  const link = host.querySelector("a");
  if (link === null) throw new Error("no link rendered");
  return link;
}

const click = (link: HTMLElement, init: MouseEventInit = {}) =>
  act(() => {
    link.dispatchEvent(new MouseEvent("click", { bubbles: true, cancelable: true, ...init }));
  });

/** Where the page at `to`, put in place of the one opened from `from`, says it came from. */
const cameFrom = (from: Route, to: Route) => {
  navigate(from);
  navigate({ name: "shell", id: "gone" });
  navigateInstead(to);
  const seen: (Route | undefined)[] = [];
  const root = createRoot(document.createElement("div"));
  roots.push(root);
  const Reader = () => {
    seen.push(useCameFrom());
    return null;
  };
  act(() => root.render(createElement(Reader)));
  return seen.at(-1);
};

describe("navigateInstead", () => {
  it("puts a page in another's place, in the same entry of the history", () => {
    navigate({ name: "shell", id: "gone" });
    const { length } = window.history;
    navigateInstead({ name: "tasks" });
    expect([window.location.pathname, window.history.length - length]).toEqual(["/tasks", 0]);
  });

  it("keeps where the page in its place was opened from, unless that is itself", () => {
    const settings: Route = { name: "settings" };
    expect([cameFrom(settings, { name: "tasks" }), cameFrom(settings, settings)]).toEqual([
      settings,
      undefined,
    ]);
  });
});

/** What the page's entry in the history keeps. */
const entry = (): unknown => window.history.state;

const file = (path: string): Route => ({ name: "notebook-file", path });

describe("the router", () => {
  it("keeps where the notebook was opened from through its files, and only through them", () => {
    navigate({ name: "task", id: "LK-214" });
    navigate(file("tasks/LK-214/plan.md"));
    navigate(file("tasks/LK-214/notes.md"));
    const kept = entry();
    navigate({ name: "tasks" });
    const after = entry();
    window.history.replaceState(null, "", "/notebook/a.md");
    navigate(file("b.md"));
    expect([kept, after, entry()]).toEqual([
      { from: "/tasks/LK-214" },
      { from: "/notebook/tasks/LK-214/notes.md" },
      null,
    ]);
  });

  it("tells each reader each route the page moves to", () => {
    const seen = watchRoute();
    act(() => navigate({ name: "task", id: "t1" }));
    act(() => navigate({ name: "settings" }));
    expect(seen).toEqual([{ name: "needs-you" }, { name: "task", id: "t1" }, { name: "settings" }]);
  });

  it("follows the page's path when it moves by history, as back and forward do", () => {
    const seen = watchRoute();
    act(() => {
      window.history.pushState(null, "", "/tasks");
      window.dispatchEvent(new PopStateEvent("popstate"));
    });
    expect(seen).toEqual([{ name: "needs-you" }, { name: "tasks" }]);
  });

  it("adds a history entry for each move, and none to replace one or stay put", () => {
    const start = window.history.length;
    act(() => navigate({ name: "tasks" }));
    act(() => navigate({ name: "tasks" }));
    act(() => navigate({ name: "settings" }, { replace: true }));
    expect([window.history.length - start, window.location.pathname]).toEqual([1, "/settings"]);
  });

  it("counts a file opened in an agent's Details, and left by history, as no move to another place", () => {
    const moves = new Set<string>();
    const Mover = () => {
      moves.add(useMove());
      return null;
    };
    const root = createRoot(document.createElement("div"));
    roots.push(root);
    navigate({ name: "agent", id: "a" });
    act(() => root.render(createElement(Mover)));
    act(() => navigateWithin({ name: "agent", id: "a", file: "x.md" }));
    act(() => navigateWithin({ name: "agent", id: "a", file: "y.md" }));
    act(() => {
      window.history.replaceState(null, "", "/agents/a");
      window.dispatchEvent(new PopStateEvent("popstate"));
    });
    const within = moves.size;
    act(() => navigateWithin({ name: "agent", id: "a", file: "x.md" }));
    act(() => navigate({ name: "agent", id: "a" }));
    const asked = moves.size;
    act(() => navigate({ name: "agent", id: "b", file: "x.md" }));
    expect([within, asked, moves.size]).toEqual([1, 2, 3]);
  });

  it("reads a path no route takes as none", () => {
    window.history.replaceState(null, "", "/nowhere");
    expect(watchRoute()).toEqual([undefined]);
  });
});

describe("a route link", () => {
  it("links to its route's path, and goes there in place on a plain click", () => {
    const link = renderLink({ name: "agent", id: "a 1" });
    const before = link.getAttribute("aria-current");
    click(link);
    expect([link.getAttribute("href"), before, window.location.pathname]).toEqual([
      "/agents/a%201",
      null,
      "/agents/a%201",
    ]);
    expect(link.getAttribute("aria-current")).toBe("page");
  });

  it("goes nowhere on a click that what it is in took", () => {
    const asked: Route[] = [];
    click(renderLink({ name: "settings" }, (to) => asked.push(to) > 0));
    expect([asked, window.location.pathname]).toEqual([[{ name: "settings" }], "/"]);
  });

  it("leaves a click that opens elsewhere to the browser", () => {
    const link = renderLink({ name: "settings" });
    const taken = [
      { metaKey: true },
      { ctrlKey: true },
      { shiftKey: true },
      { altKey: true },
      { button: 1 },
    ].map((init) => {
      const event = new MouseEvent("click", { bubbles: true, cancelable: true, ...init });
      act(() => {
        link.dispatchEvent(event);
      });
      return event.defaultPrevented;
    });
    // Not taken in place, the browser follows it as it would any link.
    expect(taken).toEqual([false, false, false, false, false]);
  });
});
