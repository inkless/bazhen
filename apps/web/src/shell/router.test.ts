// @vitest-environment happy-dom
import { act, createElement } from "react";
import { type Root, createRoot } from "react-dom/client";
import { array, assert, constantFrom, property, tuple } from "fast-check";
import { afterEach, beforeEach, describe, expect, it } from "vitest";
import {
  closeOver,
  dropChartOver,
  currentOver,
  isAnyOver,
  LinksTaken,
  navigate,
  followSteps,
  isPersonsMove,
  navigateInstead,
  navigateWithin,
  openChartOver,
  openOver,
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

/** Where the page says it came from. */
function cameFromNow(): Route | undefined {
  const seen: (Route | undefined)[] = [];
  const root = createRoot(document.createElement("div"));
  roots.push(root);
  const Reader = () => {
    seen.push(useCameFrom());
    return null;
  };
  act(() => root.render(createElement(Reader)));
  act(() => root.unmount());
  return seen.at(-1);
}

/** Where the page at `to`, put in place of the one opened from `from`, says it came from. */
const cameFrom = (from: Route, to: Route) => {
  navigate(from);
  navigate({ name: "shell", id: "gone" });
  navigateInstead(to);
  return cameFromNow();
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
      { name: "tasks" },
    ]);
  });

  it("is no move of the person's, until they make one, by a step of the browser's too", () => {
    const stop = followSteps();
    const told: boolean[] = [];
    for (const move of [
      () => navigate({ name: "needs-you" }),
      () => void window.dispatchEvent(new PopStateEvent("popstate")),
    ]) {
      navigateInstead({ name: "needs-you" });
      told.push(isPersonsMove());
      move();
      told.push(isPersonsMove());
    }
    stop();
    expect(told).toEqual([false, true, false, true]);
  });
});

/** What the page's entry in the history keeps. */
const entry = (): unknown => window.history.state;

const file = (path: string): Route => ({ name: "notebook-file", path });

const PLACES: readonly Route[] = [
  { name: "needs-you" },
  { name: "settings" },
  { name: "presets" },
  { name: "presets", show: { of: "preset", key: "lead" } },
  { name: "agent", id: "a" },
  { name: "agent", id: "a", file: "x.md" },
  { name: "agent", id: "b" },
  file("a.md"),
  file("b.md"),
];
const GOINGS = ["on", "into", "back"] as const;

/** The paths passed by following each way back to its end, the page's own first. */
function passedBack(): string[] {
  const passed = [window.location.pathname];
  for (let from = cameFromNow(); from !== undefined && passed.length < 50; from = cameFromNow()) {
    navigate(from, { going: "back" });
    passed.push(window.location.pathname);
  }
  return passed;
}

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
      { from: "/tasks/LK-214", before: ["/needs-you"] },
      {
        from: "/notebook/tasks/LK-214/notes.md",
        before: ["/needs-you", "/tasks/LK-214"],
      },
      null,
    ]);
  });

  it("reads an entry kept before it held more than one place, and one of another make as none", () => {
    window.history.replaceState({ from: "/tasks" }, "", "/settings");
    navigate({ name: "presets" });
    const old = entry();
    window.history.replaceState({ from: "/tasks", before: "x" }, "", "/settings");
    navigate({ name: "presets" });
    const odd = entry();
    window.history.replaceState({ before: ["/tasks"] }, "", "/settings");
    navigate({ name: "presets" });
    expect([old, odd, entry()]).toEqual([
      { from: "/settings", before: ["/tasks"] },
      { from: "/settings", before: ["/tasks"] },
      { from: "/settings" },
    ]);
  });

  it("takes a page for the same whatever stands behind its path", () => {
    window.history.replaceState(null, "", "/needs-you/?row=1#x");
    navigate({ name: "settings" });
    const first = entry();
    navigate({ name: "needs-you" });
    navigate({ name: "settings" });
    expect([first, entry()]).toEqual([{ from: "/needs-you" }, { from: "/needs-you" }]);
  });

  it("goes back by ways back to an end, past no page twice, however the person moved", () => {
    const moves = array(tuple(constantFrom(...PLACES), constantFrom(...GOINGS)), {
      maxLength: 40,
    });
    assert(
      property(moves, (made) => {
        window.history.replaceState(null, "", "/");
        for (const [to, going] of made) navigate(to, { going });
        const passed = passedBack();
        expect(passed.length).toBeLessThanOrEqual(21);
        expect(new Set(passed).size).toBe(passed.length);
      }),
      { numRuns: 1_000 },
    );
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

describe("a chart over the page", () => {
  it("is a step of its own too, and is no picture's path", async () => {
    navigate({ name: "tasks" });
    const steps = window.history.length;
    openChartOver("2 77");
    expect([isAnyOver(), currentOver(), window.history.length]).toEqual([
      true,
      undefined,
      steps + 1,
    ]);
    expect(window.history.state).toMatchObject({ chart: "2 77" });
    const back = new Promise((done) => window.addEventListener("popstate", done, { once: true }));
    closeOver();
    await back;
    expect([isAnyOver(), window.location.pathname]).toEqual([false, "/tasks"]);
  });

  it("is forgotten in place, with what is behind the page kept", () => {
    navigate({ name: "tasks" });
    const before: unknown = window.history.state;
    openChartOver("2 77");
    const steps = window.history.length;
    dropChartOver();
    expect([isAnyOver(), window.history.length]).toEqual([false, steps]);
    expect(window.history.state).toEqual(before);
    openOver("tasks/a.png");
    dropChartOver();
    expect(currentOver()).toBe("tasks/a.png");
  });
});

describe("a picture over the page", () => {
  it("is one step of the page's own address, which closing it takes back", async () => {
    navigate({ name: "settings" });
    navigate({ name: "tasks" });
    const steps = window.history.length;
    openOver("tasks/LK-1/cart.png");
    const open = [currentOver(), window.location.pathname, cameFromNow(), window.history.length];
    expect(open).toEqual(["tasks/LK-1/cart.png", "/tasks", { name: "settings" }, steps + 1]);
    const back = new Promise((done) => window.addEventListener("popstate", done, { once: true }));
    closeOver();
    await back;
    expect([currentOver(), window.location.pathname, cameFromNow()]).toEqual([
      undefined,
      "/tasks",
      { name: "settings" },
    ]);
  });

  it("is on no page gone to from it, and there is nothing to close where none is open", () => {
    openOver("tasks/LK-1/cart.png");
    navigate({ name: "tasks" });
    const steps = window.history.length;
    closeOver();
    expect([currentOver(), window.location.pathname, window.history.length]).toEqual([
      undefined,
      "/tasks",
      steps,
    ]);
  });
});
