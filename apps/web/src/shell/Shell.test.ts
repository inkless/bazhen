// @vitest-environment happy-dom
import { Button, type ButtonProps } from "@bazhen/web-ui/Button.tsx";
import { Dialog } from "@bazhen/web-ui/Dialog.tsx";
import { Fragment, type ReactNode, act, createElement, use, useReducer } from "react";
import { type Root, createRoot } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { fakeHost } from "../host/host.fixture.ts";
import { HostContext } from "../host/hooks.ts";
import { useBeginning } from "./beginning.ts";
import { DetailsButton, DetailsTabContext } from "./DetailsButton.tsx";
import { DeviceContext, createDeviceStore } from "./device-settings.ts";
import { usePageLayout } from "../subjects/page-layout.ts";
import { pluginRow, pluginsBody } from "../subjects/plugins.fixture.ts";
import { usePanels } from "../subjects/panels.ts";
import { fakeSubjects, wireId } from "../subjects/subjects.fixture.ts";
import { ConfigAskContext, LeaveDetails } from "./frame.ts";
import { FleetWay, PageLink, PageMessage, WayOut } from "./PageMessage.tsx";
import { type Listed, rowsBody } from "./projects.fixture.ts";
import { RailHead, useStartFirst } from "./RailLists.tsx";
import { followOpenFiles } from "./open-files.ts";
import { navigate, navigateWithin } from "./router.tsx";
import { useNewProject } from "./new-project.ts";
import type { Route } from "./routes.ts";
import { ScreenLine } from "./ScreenLine.tsx";
import { ScrollPane } from "./ScrollPane.tsx";
import { useStartForm } from "./start-form.ts";
import {
  type Making,
  type Screen,
  type Screens,
  Shell,
  type ShellProps,
  type Starting,
} from "./Shell.tsx";

/** A screen naming the route it was given, params and all. */
const named = (route: Route) => createElement("output", null, JSON.stringify(route));
/** The same screen for every route. */
const everywhere = (screen: Screen): Screens => ({
  "needs-you": screen,
  agent: screen,
  shell: screen,
  tasks: screen,
  task: screen,
  "task-file": screen,
  notebook: screen,
  "notebook-file": screen,
  "notebook-folder": screen,
  settings: screen,
  spending: screen,
  presets: screen,
});

/** Screens that draw the way to their Details, as a terminal's line does. */
const SCREENS = everywhere({
  centre: (route) => createElement(Fragment, null, named(route), createElement(DetailsButton)),
  details: named,
});

/** What a screen with tabs draws of them: Details, or what they are in place of. */
function OwnTabs() {
  const details = use(DetailsTabContext);
  if (details === null) return null;
  return createElement(
    "section",
    null,
    createElement("button", { type: "button", onClick: details.onPick }, "Details"),
    details.isPicked ? details.panel : createElement("b", { tabIndex: -1 }, "terminal"),
  );
}

/** Screens that have tabs in a compact window. */
const TABBED = everywhere({
  centre: () => createElement(OwnTabs),
  details: named,
  hasTabs: true,
});

/** Screens with no Details of their own. */
const PLAIN = everywhere({ centre: named });

/** Screens of which Settings alone goes without the rail. */
const RAIL_LESS: Screens = { ...PLAIN, settings: { centre: named, noRail: true } };

/** A screen naming its route, as `named` does, inside a scroll pane. */
const inPane = (route: Route) => createElement(ScrollPane, { label: "List" }, named(route));
const PANED = everywhere({ centre: inPane, details: named });

/** A whole-page message with a way on. */
const Message = () =>
  createElement(
    PageMessage,
    { title: "Nothing." },
    createElement(PageLink, { to: { name: "tasks" } }, "Go to Tasks"),
  );

/** The message, once its button is pressed. */
function Late() {
  const [isRead, read] = useReducer(() => true, false);
  return isRead ? createElement(Message) : createElement("button", { onClick: read }, "Load");
}

/** Details with nothing left to show, once their button is pressed. */
function Going() {
  const [isGone, go] = useReducer(() => true, false);
  return isGone ? createElement(LeaveDetails) : createElement("button", { onClick: go }, "Go");
}

/** A way to have Shells over the whole screen, and the name of the panel that may be. */
function Filling() {
  const { fill, over } = usePanels();
  return createElement(
    Fragment,
    null,
    createElement("button", { onClick: () => fill("shells") }, "Fill"),
    createElement("mark", null, over?.panel ?? "none"),
  );
}

const roots: Root[] = [];

/** Sizes the window `width` by `height`, telling the page as a resize would. */
function resize(width: number, height: number) {
  Object.defineProperty(window, "innerWidth", { configurable: true, value: width });
  Object.defineProperty(window, "innerHeight", { configurable: true, value: height });
  window.dispatchEvent(new Event("resize"));
}

/** The fleet's width beside the centre, as shell.css has it. */
const RAIL = { large: 340, expanded: 312 };

/** Nothing here lays the page out, so the centre says the width shell.css gives it. */
function centreWidth(centre: Element) {
  const { size = "", rail } = centre.closest<HTMLElement>(".bz-shell")?.dataset ?? {};
  const taken = rail === "hidden" ? undefined : Reflect.get(RAIL, size);
  return window.innerWidth - Number(taken ?? 0);
}

beforeEach(() => {
  vi.spyOn(HTMLElement.prototype, "clientWidth", "get").mockImplementation(function (
    this: HTMLElement,
  ) {
    return this.matches(".bz-shell-centre") ? centreWidth(this) : 0;
  });
  vi.stubGlobal(
    "ResizeObserver",
    class {
      readonly #wake: () => void;
      constructor(wake: () => void) {
        this.#wake = wake;
      }
      observe() {
        window.addEventListener("resize", this.#wake);
      }
      unobserve() {}
      disconnect() {
        window.removeEventListener("resize", this.#wake);
      }
    },
  );
});

afterEach(() => {
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
  resize(1024, 768);
  for (const root of roots.splice(0)) act(() => root.unmount());
  document.body.replaceChildren();
  vi.restoreAllMocks();
});

/** The shell at `path`, over fake stores, drawn into the document. */
function openShell(
  path: string,
  screens = SCREENS,
  rail?: ReactNode,
  startAgent?: ShellProps["startAgent"],
  newProject?: ShellProps["newProject"],
  { host } = fakeHost(),
  reload?: ShellProps["reload"],
) {
  window.history.replaceState(null, "", path);
  const entries = window.history.length;
  const container = document.body.appendChild(document.createElement("div"));
  // The page's root, which React Aria makes inert behind a modal, as the app's keys read it.
  container.id = "root";
  const root = createRoot(container);
  roots.push(root);
  const fake = fakeSubjects();
  const page = createElement(
    fake.Provide,
    null,
    createElement(Shell, { screens, rail, startAgent, newProject, ...(reload && { reload }) }),
  );
  const device = createDeviceStore({ storage: host.storage, events: window });
  act(() =>
    root.render(
      createElement(
        HostContext,
        { value: host },
        createElement(DeviceContext, { value: device }, page),
      ),
    ),
  );
  /** What the centre shows: the screen's, or the shell's own not-found state. */
  const centre = () =>
    (container.querySelector("main output") ?? container.querySelector("main .empty-state"))
      ?.textContent ?? "";
  return { centre, entries, container, fake };
}

/** The fleet view's body with one agent live. */
const ONE_AGENT = {
  fields: { liveCount: 1 },
  lists: {
    groups: [
      {
        id: "grp_lark",
        environmentId: wireId("env", 1),
        project: "lark",
        agentIds: [wireId("agent", 1)],
      },
    ],
    agents: [
      {
        id: wireId("agent", 1),
        label: "@lark-3",
        name: "lark-3",
        project: "lark",
        harness: "claude-code",
        state: "running",
        activity: null,
        needsYou: false,
        shells: { total: 0, busy: 0 },
        startOverdueAt: null,
        startPhase: null,
        remote: false,
        headline: null,
        stateChangedAt: "2026-12-20T10:00:00.000Z",
        contextUsedPercent: null,
        background: null,
        pinned: false,
        model: null,
        labels: {},
      },
    ],
  },
};

/** Answers the projects' view with `projects`, or else with lark. */
function listProjects(fake: ReturnType<typeof fakeSubjects>, projects: readonly Listed[]) {
  const opened = fake.sent.filter((s) => s.type === "open");
  for (const { sub, view } of opened) {
    if (view === "work.projects") act(() => fake.view(sub, rowsBody(projects)));
  }
}

/** Answers the agents view `fake` was asked for with one agent of lark, and the projects' with that. */
function listOneAgent(fake: ReturnType<typeof fakeSubjects>) {
  const opened = fake.sent.filter((s) => s.type === "open").filter((s) => s.view === "agents");
  for (const { sub } of opened) act(() => fake.view(sub, ONE_AGENT));
  listProjects(fake, [[2, "lark"]]);
}

describe("the shell", () => {
  it("opens on Needs you in place of /, adding no history entry", () => {
    const { entries, container } = openShell("/");
    const current = container.querySelector('.bz-shell-top a[aria-current="page"]');
    expect([
      window.location.pathname,
      window.history.length - entries,
      current?.textContent,
    ]).toEqual(["/needs-you", 0, expect.stringContaining("Needs you")]);
  });

  it("marks Tasks in its top bar on a task's page, as what the page is within, and not on a file's", () => {
    const { container } = openShell("/tasks");
    const marked = (route: Route) => {
      act(() => navigate(route));
      const link = container.querySelector('.bz-shell-top a[href="/tasks"]');
      return link?.getAttribute("aria-current");
    };
    expect([
      marked({ name: "tasks" }),
      marked({ name: "task", id: "LK-214" }),
      marked({ name: "notebook-file", path: "tasks/LK-214/plan.md" }),
    ]).toEqual(["page", "true", null]);
  });

  it("marks Notebook in its top bar on its first page, and on a file's as what the page is within", () => {
    const { container } = openShell("/tasks");
    const marked = (route: Route) => {
      act(() => navigate(route));
      const link = container.querySelector('.bz-shell-top a[href="/notebook"]');
      return link?.getAttribute("aria-current");
    };
    expect([
      marked({ name: "task", id: "LK-214" }),
      marked({ name: "notebook" }),
      marked({ name: "notebook-file", path: "tasks/LK-214/plan.md" }),
    ]).toEqual([null, "page", "true"]);
  });

  it("links to Tasks from its top bar, marking the link there as the page it is on", () => {
    resize(1280, 800);
    const { container } = openShell("/needs-you");
    const link = () => container.querySelector<HTMLElement>('.bz-shell-top a[href="/tasks"]');
    const before = link()?.getAttribute("aria-current");
    act(() => link()?.click());
    expect([before, window.location.pathname, link()?.getAttribute("aria-current")]).toEqual([
      null,
      "/tasks",
      "page",
    ]);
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

  it("hands the centre's screen the window's size class, as it changes", () => {
    resize(1280, 800);
    const { centre } = openShell(
      "/tasks",
      everywhere({ centre: (_, size) => createElement("output", null, size) }),
    );
    const seen = [centre()];
    act(() => resize(390, 844));
    seen.push(centre());
    expect(seen).toEqual(["large", "compact"]);
  });
});

/** A press of an arrow on the edge of Details, let go after `times` of it. */
function pressEdge(key: string, times: number) {
  const edge = document.querySelector<HTMLElement>("[role=separator]");
  const tell = (type: string) =>
    act(() => void edge?.dispatchEvent(new KeyboardEvent(type, { key, bubbles: true })));
  for (let n = 0; n < times; n += 1) tell("keydown");
  tell("keyup");
}

/** How wide its edge says Details are. */
const detailsWidth = () =>
  document.querySelector("[role=separator]")?.getAttribute("aria-valuenow");

/** How wide the grid that Details and the screen are in is told to draw them. */
const drawnWidth = () =>
  document
    .querySelector<HTMLElement>(".bz-shell-under-line")
    ?.style.getPropertyValue("--panel-width");

/** How wide its edge says they can be. */
const widest = () => document.querySelector("[role=separator]")?.getAttribute("aria-valuemax");

describe("the edge of Details", () => {
  it("resizes them for every screen", () => {
    resize(1600, 900);
    openShell("/tasks");
    pressEdge("ArrowLeft", 2);
    act(() => navigate({ name: "settings" }));
    expect([detailsWidth(), drawnWidth()]).toEqual(["404", "404px"]);
  });

  it("gives way in a narrow window and is as it was in a wide one again", () => {
    resize(2200, 1200);
    openShell("/tasks");
    pressEdge("ArrowLeft", 20);
    const seen = [detailsWidth()];
    for (const width of [1400, 1200, 2200]) {
      act(() => resize(width, 1200));
      seen.push(detailsWidth());
    }
    expect(seen).toEqual(["692", "540", "340", "692"]);
  });

  it("has the rail's room too on a screen that goes without the rail", () => {
    resize(1400, 900);
    const bare: Screen = { centre: named, details: named, noRail: true };
    openShell("/tasks", { ...SCREENS, settings: bare });
    const before = widest();
    act(() => navigate({ name: "settings" }));
    expect([before, widest()]).toEqual(["540", "880"]);
  });

  it("goes back to the usual width on a double click", () => {
    resize(1600, 900);
    openShell("/tasks");
    pressEdge("ArrowLeft", 2);
    const seen = [detailsWidth(), drawnWidth()];
    const edge = document.querySelector("[role=separator]");
    act(() => void edge?.dispatchEvent(new MouseEvent("dblclick", { bubbles: true })));
    seen.push(detailsWidth(), drawnWidth());
    expect(seen).toEqual(["404", "404px", "372", "372px"]);
  });

  it("is there only while Details are beside the screen, which they are again once there is room", () => {
    resize(1600, 900);
    const { container } = openShell("/tasks");
    act(() => press(container, "main button", "Hide Details"));
    act(() => press(container, "main button", "Details"));
    const counts = [1600, 1180, 1150, 390, 900, 1600].map((width) => {
      act(() => resize(width, 900));
      return [".bz-shell-details", "[role=separator]"].map(
        (one) => document.querySelectorAll(one).length,
      );
    });
    expect(counts).toEqual([
      [1, 1],
      [1, 1],
      [0, 0],
      [0, 0],
      [0, 0],
      [1, 1],
    ]);
  });
});

describe("config.toml's keys in the shell", () => {
  it("draws and does the keys config.toml gives, as it changes, with no reload", () => {
    resize(1280, 800);
    const { container, fake } = openShell("/needs-you");
    const sub = fake.sent.filter((s) => s.type === "open").find((s) => s.view === "keys")?.sub;
    const hint = () =>
      [...container.querySelectorAll("button")].find((b) => b.textContent?.startsWith("Go to"))
        ?.textContent;
    const before = hint();
    act(() =>
      fake.view(Number(sub), {
        fields: { problemCount: 0 },
        lists: { app: [{ id: "goto", chords: ["mod+j"] }], problems: [] },
      }),
    );
    const init = { key: "J", code: "KeyJ", ctrlKey: true, shiftKey: true, cancelable: true };
    act(() => void window.dispatchEvent(new KeyboardEvent("keydown", init)));
    expect([before === hint(), document.querySelectorAll('[role="dialog"]').length]).toEqual([
      false,
      1,
    ]);
    expect(hint()).toContain("J");
  });
});

/** Settings' part for config.toml, as far as it is asked to reload the file. */
function Asked() {
  return createElement("b", null, use(ConfigAskContext)?.isAsked === true ? "asked" : "not asked");
}
const askedOf = () => document.querySelector("main b")?.textContent;
const ASKED: Screens = everywhere({ centre: () => createElement(Asked) });
/** Types `name` in Go to, and picks the action it finds. */
function pickTyped(name: string) {
  chord("KeyK", "K");
  const field = document.querySelector<HTMLInputElement>(".command-palette-input");
  act(() => {
    Reflect.set(HTMLInputElement.prototype, "value", name, field);
    field?.dispatchEvent(new Event("input", { bubbles: true }));
  });
  pick(name);
}

describe("the two reloads in the shell", () => {
  it("loads the page anew from Go to, as the page's own Reload does", () => {
    resize(1280, 800);
    const reload = vi.fn<() => void>();
    openShell("/tasks", PLAIN, undefined, undefined, undefined, undefined, reload);
    pickTyped("Reload Page");
    expect(reload.mock.calls).toEqual([[]]);
  });

  it("goes to Settings to reload config.toml, and forgets it once Settings is left", () => {
    resize(1280, 800);
    openShell("/tasks", ASKED);
    const before = askedOf();
    pickTyped("Reload config.toml");
    expect([before, window.location.pathname, askedOf()]).toEqual([
      "not asked",
      "/settings",
      "asked",
    ]);
    act(() => navigate({ name: "tasks" }));
    act(() => navigate({ name: "settings" }));
    expect(askedOf()).toBe("not asked");
  });
});

/**
 * What an element says: a button's label without its key hint, or its text. Only a button's own
 * label is read, so focus fallen to the page reads as the page's text, never a button's.
 */
const said = (element: Element | null) => {
  const button = element?.closest("button");
  const label = button?.querySelector(".button-label") ?? element;
  return label?.textContent || (button?.getAttribute("aria-label") ?? "");
};

/** The shell's landmarks in `container`, and the buttons of panels not shown, by preset and name. */
function regions(container: HTMLElement) {
  const found = (selector: string) =>
    [...container.querySelectorAll(selector)].map(
      (e) =>
        `${e.tagName.toLowerCase()}:${e.getAttribute("aria-label") ?? (e.tagName === "MAIN" ? "" : said(e))}`,
    );
  return found('nav, main, aside, [role="tablist"], [role="tab"], button[aria-pressed="false"]');
}

/** Clicks the button in `container` that `selector` finds and `text` names. */
function press(container: HTMLElement, selector: string, text: string) {
  const button = [...container.querySelectorAll<HTMLElement>(selector)].find(
    (element) => said(element) === text,
  );
  button?.click();
}

/** A screen with the button that focuses on its page. */
function Focuses() {
  const { toggleFocus } = usePageLayout();
  const focus: ButtonProps = { onPress: toggleFocus, children: "Focus" };
  return createElement(Button, focus);
}

/** What the screen drew in Details, in its panel or its sheet. */
const inDetails = () => document.querySelector("aside output")?.textContent;

/** What the lists handed to the shell say, where its rail draws them. */
const inRail = () => document.querySelector('nav[aria-label="Rail"] .lists')?.textContent;

/** The links and buttons `selector` finds in the page, by what each says, its key hint left out. */
const controls = (selector: string) =>
  [...document.querySelectorAll(`${selector} :is(a, button)`)].map((element) =>
    element.tagName === "A" ? (element.firstChild?.textContent ?? "").trim() : said(element),
  );

/** What `element` is described by, as a screen reader says it after its name. */
const described = (element: Element) =>
  document.getElementById(element.getAttribute("aria-describedby") ?? "")?.textContent;

/** Answers each open of the Needs you view with `openCount` things open. */
function openNeeds(fake: ReturnType<typeof fakeSubjects>, openCount: number) {
  const body = {
    fields: { closedCount: 0, openCount, openings: [], unansweredAt: [] },
    lists: { open: [], closed: [] },
  };
  const opened = fake.sent.filter((s) => s.type === "open").filter((s) => s.view === "needs_you");
  for (const { sub } of opened) act(() => fake.view(sub, body));
}

/** The top bar's way to Needs you: its class, and its words without its key. */
const needsInBar = () => {
  const link = document.querySelector(".bz-shell-top > a");
  const words = [...(link?.childNodes ?? [])].filter(
    (node) => !(node instanceof Element && node.matches("[hidden], [aria-hidden]")),
  );
  return [link?.className, words.map((node) => node.textContent).join("")];
};

/** What the top bar in `container` draws, in order, each by its name or else its class. */
const drawnInBar = (container: HTMLElement) =>
  [...container.querySelectorAll(".bz-shell-top > :not([hidden])")].map(
    (e) => e.getAttribute("aria-label") ?? e.className,
  );

/** A list that draws what the shell gives its head, as the agents' does. */
const Headed = () => createElement("header", null, createElement(RailHead));
/** A list with no agents, as the current project's is then. */
const Emptied = () => createElement("section", null, useStartFirst());

describe("the shell's top bar", () => {
  it("reads out the keys to Needs you, Tasks and Notebook as it draws them, as the buttons beside do", () => {
    openShell("/settings");
    const all = [...document.querySelectorAll(".bz-shell-top :is(a, button)")];
    expect(all.map(described)).toEqual([
      "Control Shift B",
      "Control Shift I",
      "Control Shift O",
      "Control Shift P",
      "Control Shift K",
      "Control Shift /",
      undefined,
    ]);
  });

  it("holds Fleet first, then Needs you, Tasks, Notebook, Go to, Keys and Settings, at every size but compact", () => {
    openShell("/settings");
    const found = [1280, 1000, 700, 390].map((width) => {
      act(() => resize(width, 844));
      return controls("header.bz-shell-top");
    });
    const all = ["Fleet", "Needs you", "Tasks", "Notebook", "Go to", "Keys", "Settings"];
    expect(found).toEqual([all, all, all, []]);
  });

  it("begins with Fleet, then the project, and with the project on a screen without the fleet", () => {
    const first = (screens?: typeof RAIL_LESS) => {
      const { fake, container } = openShell("/settings", screens);
      listOneAgent(fake);
      return drawnInBar(container).slice(0, 2);
    };
    expect([first(), first(RAIL_LESS)]).toEqual([
      ["Fleet", "project-switcher"],
      ["project-switcher", expect.stringContaining("bz-shell-top-link")],
    ]);
  });

  it("fills its way to Needs you, with how many are open, only while anything is", () => {
    const { fake } = openShell("/settings");
    const seen = [needsInBar()];
    for (const count of [2, 0]) {
      openNeeds(fake, count);
      seen.push(needsInBar());
    }
    const calm = ["bz-shell-top-link", "Needs you"];
    expect(seen).toEqual([calm, ["bz-shell-top-needs", "Needs you 2"], calm]);
  });

  it.each(["/agents/a", "/shells/s", "/tasks", "/settings", "/needs-you"])(
    "counts what needs the person at every size with a bar, on %s",
    (path) => {
      const { fake } = openShell(path);
      openNeeds(fake, 7);
      const seen = [600, 700, 840, 1280].map((width) => {
        act(() => resize(width, 844));
        return needsInBar()[1];
      });
      expect(seen).toEqual(Array(4).fill("Needs you 7"));
    },
  );

  it("goes to Needs you by its link, which is then marked the page shown", () => {
    const { fake } = openShell("/settings");
    openNeeds(fake, 1);
    const link = document.querySelector<HTMLElement>(".bz-shell-top > a");
    act(() => link?.click());
    expect([window.location.pathname, link?.getAttribute("aria-current")]).toEqual([
      "/needs-you",
      "page",
    ]);
  });

  it("has the project switcher at every size, in the bar or at the head of the Fleet tab", () => {
    const { container, fake } = openShell("/settings");
    listOneAgent(fake);
    const switchers = () =>
      [...container.querySelectorAll(".project-switcher button")].map(
        (button) => button.closest(".bz-shell-top, .bz-shell-rail")?.className,
      );
    const found = [1280, 1000, 700].map((width) => {
      act(() => resize(width, 844));
      return switchers();
    });
    act(() => resize(390, 844));
    act(() => press(container, '[role="tab"]', "Fleet"));
    expect([...found, switchers()]).toEqual([
      ["bz-shell-top"],
      ["bz-shell-top"],
      ["bz-shell-top"],
      ["bz-shell-rail"],
    ]);
  });

  it("adds nothing to the rail's lists beside the centre", () => {
    resize(1280, 800);
    openShell("/settings", SCREENS, createElement(Headed));
    expect([controls(".bz-shell-rail"), document.querySelector(".bz-shell-rail header")]).toEqual([
      [],
      expect.anything(),
    ]);
  });

  it("puts the fleet away for a page of the Notebook that is focused on, and there alone", () => {
    resize(1280, 800);
    const { container } = openShell(
      "/notebook/tasks/LK-214/a.md",
      everywhere({ centre: () => createElement(Focuses) }),
    );
    const rail = () => container.querySelector(".bz-shell")?.getAttribute("data-rail");
    const seen = [rail()];
    const see = (done: () => void) => {
      act(done);
      seen.push(rail());
    };
    see(() => press(container, "button", "Focus"));
    see(() => navigate({ name: "tasks" }));
    see(() => navigate({ name: "notebook-file", path: "tasks/LK-214/b.md" }));
    see(() => press(container, ".bz-shell-top button", "Fleet"));
    see(() => press(container, ".bz-shell-top button", "Fleet"));
    see(() => press(container, "button", "Focus"));
    expect(seen).toEqual([null, "hidden", null, "hidden", null, "hidden", null]);
  });

  it("gives the drawer's list a Keys button for its head, as the drawer covers the bar", () => {
    resize(700, 800);
    const { container } = openShell("/settings", SCREENS, createElement(Headed));
    act(() => press(container, ".bz-shell-top button", "Fleet"));
    expect(controls(".bz-shell-rail")).toEqual(["Keys"]);
  });

  it("has Settings over a compact window's agents, and Needs you and Tasks in their tabs alone", () => {
    resize(390, 844);
    const { container, fake } = openShell("/settings");
    act(() => press(container, '[role="tab"]', "Fleet"));
    const plain = controls(".bz-shell-rail");
    const opened = fake.sent.filter((s) => s.type === "open").filter((s) => s.view === "plugins");
    for (const { sub } of opened) act(() => fake.view(sub, pluginsBody([pluginRow()])));
    expect([plain, controls(".bz-shell-rail")]).toEqual([
      ["Settings"],
      ["Settings, a plugin waits to be confirmed"],
    ]);
  });

  it("stays when the rail is hidden", () => {
    resize(1280, 800);
    const { container } = openShell("/settings");
    chord("KeyB", "B");
    expect([regions(container)[1], controls(".bz-shell-top")]).toEqual([
      "main:",
      ["Fleet", "Needs you", "Tasks", "Notebook", "Go to", "Keys", "Settings"],
    ]);
  });
});

/** The dialog the shell is handed, as far as it matters here: whether it is open, and on what. */
const StartDialog = ({ isOpen, project, asksProject }: Starting) =>
  isOpen &&
  createElement(
    "output",
    { className: "starting" },
    project?.name ?? (asksProject ? "asks" : "none"),
  );
/** A dialog that takes focus and gives it back, whose button says an agent started. */
function RealDialog({ onStarted, ...opening }: Starting) {
  const go: ButtonProps = {
    onPress: () => onStarted(() => navigate({ name: "tasks" })),
    children: "Go",
  };
  const props = { title: "Start an agent", ...opening, children: createElement(Button, go) };
  return createElement(Dialog, props);
}
const starting = () => document.querySelectorAll(".starting").length;
/** The project the dialog is open on. */
const startingIn = () => document.querySelector(".starting")?.textContent;

/** The dialog as it stands: out of the way or not, with a button that goes to read a preset. */
function ReadingDialog({ isOpen, isAside, onRead }: Starting) {
  const way: ButtonProps = { onPress: () => onRead("lead"), children: "Read it" };
  const stands = isAside ? "aside" : "shown";
  return (
    isOpen && createElement("div", { className: "reading", id: stands }, createElement(Button, way))
  );
}
/** A screen that says whether there is a start form to go back to, with the way there. */
function Reads({ route }: { route: Route }) {
  const toForm = useStartForm();
  const way: ButtonProps = { onPress: () => toForm?.(), children: "To the form" };
  return createElement(Fragment, null, named(route), toForm && createElement(Button, way));
}

/** Whether the form is shown, out of the way or closed, and where the page is. */
const now = () => [document.querySelector(".reading")?.id ?? "closed", window.location.pathname];
const openPage = (route: Route) => act(() => navigate(route));

describe("the start form while the person reads what presets say", () => {
  const READS = everywhere({ centre: (route) => createElement(Reads, { route }) });
  /** The shell on Tasks, its form opened and left to read the lead's text. */
  const reading = () => {
    resize(1280, 800);
    const { container } = openShell("/tasks", READS, createElement(Headed), ReadingDialog);
    act(() => press(container, ".bz-shell-rail header button", "+ Agent"));
    act(() => press(container, "button", "Read it"));
    return container;
  };

  it("is out of the way, also from one page of theirs to the next", () => {
    reading();
    const first = now();
    openPage({ name: "presets", show: { of: "text" } });
    expect([first, now()]).toEqual([
      ["aside", "/presets/lead"],
      ["aside", "/presets/all/text"],
    ]);
  });

  it("is back where it was opened by its way back", () => {
    const container = reading();
    act(() => press(container, "button", "To the form"));
    expect(now()).toEqual(["shown", "/tasks"]);
  });

  it("is back by its way back with none of the pages read behind it", () => {
    const container = reading();
    openPage({ name: "presets", show: { of: "text" } });
    act(() => press(container, "button", "To the form"));
    expect([now(), window.history.state]).toEqual([["shown", "/tasks"], null]);
  });

  it("is back where the browser goes back to where it was opened", () => {
    reading();
    act(() => {
      window.history.replaceState(null, "", "/tasks");
      window.dispatchEvent(new PopStateEvent("popstate"));
    });
    expect(now()).toEqual(["shown", "/tasks"]);
  });

  it("holds back the line that Bazhen was updated, whose reload would lose what is in it", () => {
    resize(1280, 800);
    const { container, fake } = openShell("/tasks", READS, createElement(Headed), ReadingDialog);
    const line = () => container.querySelector("main > [role=status]")?.textContent;
    act(() => fake.newPage("next"));
    const seen = [line()];
    act(() => press(container, ".bz-shell-rail header button", "+ Agent"));
    act(() => press(container, "button", "Read it"));
    seen.push(line());
    openPage({ name: "settings" });
    seen.push(line());
    expect(seen).toEqual([
      "Bazhen was updated. Reload to use the new version.Reload",
      "",
      "Bazhen was updated. Reload to use the new version.Reload",
    ]);
  });

  it("is dropped once the person goes anywhere else", () => {
    const container = reading();
    openPage({ name: "settings" });
    const left = now();
    openPage({ name: "presets" });
    expect([left, now(), container.textContent?.includes("To the form")]).toEqual([
      ["closed", "/settings"],
      ["closed", "/presets"],
      false,
    ]);
  });
});

/** Picks all projects in the switcher. */
function showAll(container: HTMLElement) {
  act(() => container.querySelector<HTMLElement>(".project-switcher button")?.click());
  act(() => document.querySelector<HTMLElement>("[role=dialog] .project-row")?.click());
}

/** A form that takes focus and gives it back, whose button says willow was made. */
function MakingForm({ onMade, ...opening }: Making) {
  const make: ButtonProps = {
    onPress: () => onMade({ id: wireId("proj", 1), name: "willow", folder: "/willow" }),
    children: "Make",
  };
  const props = { title: "New project", ...opening, children: createElement(Button, make) };
  return createElement(Dialog, props);
}

/** A screen that asks for the form. */
function Asks() {
  const openNew = useNewProject();
  const ask: ButtonProps = { onPress: () => openNew?.(), children: "Ask" };
  return createElement(Button, ask);
}

describe("making a project from the shell", () => {
  it("opens the form for a screen that asks", () => {
    resize(1280, 800);
    const screens = everywhere({ centre: () => createElement(Asks) });
    const { container } = openShell("/settings", screens, undefined, undefined, MakingForm);
    act(() => press(container, "main button", "Ask"));
    expect(document.querySelector("[role=dialog] h2")?.textContent).toBe("New project");
  });

  it("makes it current, with focus on the button that starts its first agent there", async () => {
    resize(1280, 800);
    const rail = createElement(Emptied);
    const { container, fake } = openShell("/settings", SCREENS, rail, StartDialog, MakingForm);
    listOneAgent(fake);
    act(() => container.querySelector<HTMLElement>(".project-switcher button")?.click());
    act(() => press(document.body, "[role=dialog] button", "+ New project"));
    act(() => press(document.body, "[role=dialog] button", "Make"));
    // React Aria gives focus back a frame after its dialog has gone.
    await act(() => new Promise((resolve) => setTimeout(resolve, 50)));
    const focused = document.activeElement;
    act(() => document.querySelector<HTMLElement>("button:focus")?.click());
    expect([
      document.querySelector("[role=dialog]"),
      said(focused),
      startingIn(),
      window.location.pathname,
    ]).toEqual([null, "Start an agent", "willow", "/settings"]);
  });
});

/** A screen that says whether Bazhen is empty, with a button for each way to begin it is given. */
function Begins() {
  const { isEmpty, startAgent } = useBeginning();
  const openNew = useNewProject();
  const start: ButtonProps = { onPress: () => startAgent?.(), children: "Begin" };
  const make: ButtonProps = { onPress: () => openNew?.(), children: "Make one" };
  return createElement(
    Fragment,
    null,
    createElement("output", null, String(isEmpty)),
    startAgent !== null && createElement(Button, start),
    openNew !== null && createElement(Button, make),
  );
}
const BEGINS = everywhere({ centre: () => createElement(Begins) });

/**
 * Answers the agents view with `live` agents of lark, the projects' with `made`, and
 * the shells' with a count of `shells`.
 */
function listFleet(
  fake: ReturnType<typeof fakeSubjects>,
  live: 0 | 1,
  made: readonly Listed[],
  shells = 0,
) {
  const none = { fields: { liveCount: 0 }, lists: {} };
  for (const s of fake.sent.filter((sent) => sent.type === "open")) {
    if (s.view === "agents") act(() => fake.view(s.sub, live === 0 ? none : ONE_AGENT));
    if (s.view === "shells") {
      act(() => fake.view(s.sub, { fields: { shellCount: shells }, lists: {} }));
    }
  }
  listProjects(fake, made);
}

/** The subscription `fake` was asked to open of `view`. */
const subOf = ({ sent }: ReturnType<typeof fakeSubjects>, view: string) =>
  sent.flatMap((s) => (s.type === "open" && s.view === view ? [s.sub] : []))[0] ?? -1;

const railButtons = () => controls(".bz-shell-rail");

describe("a Bazhen with nothing in it", () => {
  it("is empty without a project, a live agent or an open shell, whatever has ended", () => {
    const found = (
      [
        [0, [], 0],
        [1, [], 0],
        [0, [[2, "lark"]], 0],
        [0, [], 1],
      ] as const
    ).map(([live, made, shells]) => {
      const { centre, fake } = openShell("/needs-you", BEGINS);
      const before = centre();
      listFleet(fake, live, made, shells);
      return [before, centre()];
    });
    expect(found).toEqual([
      ["undefined", "true"],
      ["undefined", "false"],
      ["undefined", "false"],
      ["undefined", "false"],
    ]);
  });

  it("isn't called empty when its projects can't be read", () => {
    const { centre, fake } = openShell("/needs-you", BEGINS);
    act(() => fake.view(subOf(fake, "agents"), { fields: { liveCount: 0 }, lists: {} }));
    act(() => fake.view(subOf(fake, "shells"), { fields: { shellCount: 0 }, lists: {} }));
    const before = centre();
    const sub = subOf(fake, "work.projects");
    act(() => fake.tell({ type: "gone", sub, gen: fake.opened(sub).gen, reason: "too_large" }));
    expect([before, centre()]).toEqual(["undefined", "false"]);
  });

  it("gives Needs you both ways to begin, on a phone too", () => {
    const found = [1280, 390].map((width) => {
      resize(width, 844);
      const { container } = openShell("/needs-you", BEGINS, undefined, StartDialog, MakingForm);
      act(() => press(container, "main button", "Begin"));
      act(() => press(container, "main button", "Make one"));
      return [starting(), document.querySelectorAll("[role=dialog]").length];
    });
    expect(found).toEqual([
      [1, 1],
      [2, 2],
    ]);
  });

  it("has the first agent's button in the rail everywhere but beside the welcome", () => {
    resize(1280, 800);
    const rail = createElement(Emptied);
    const { container, fake } = openShell("/needs-you", BEGINS, rail, StartDialog);
    const unread = railButtons();
    listFleet(fake, 0, []);
    const beside = railButtons();
    act(() => navigate({ name: "tasks" }));
    const elsewhere = railButtons();
    act(() => navigate({ name: "needs-you" }));
    act(() => resize(390, 844));
    act(() => press(container, '[role="tab"]', "Fleet"));
    const phone = railButtons();
    expect([unread, beside, elsewhere, phone.includes("Start an agent")]).toEqual([
      ["Start an agent"],
      [],
      ["Start an agent"],
      true,
    ]);
  });

  it("puts focus on the rail's button for the first agent of a project made there", async () => {
    resize(1280, 800);
    const rail = createElement(Emptied);
    const { container, fake } = openShell("/needs-you", BEGINS, rail, StartDialog, MakingForm);
    listFleet(fake, 0, []);
    act(() => press(container, "main button", "Make one"));
    act(() => press(document.body, "[role=dialog] button", "Make"));
    // React Aria gives focus back a frame after its dialog has gone.
    await act(() => new Promise((resolve) => setTimeout(resolve, 50)));
    expect(said(document.activeElement)).toBe("Start an agent");
  });
});

describe("starting an agent from the shell", () => {
  it("has + Agent in the head of the rail's list at every size", () => {
    const { container } = openShell("/settings", SCREENS, createElement(Headed), StartDialog);
    const found = [1280, 1000].map((width) => {
      act(() => resize(width, 844));
      return controls(".bz-shell-rail header");
    });
    act(() => resize(700, 844));
    act(() => press(container, ".bz-shell-top button", "Fleet"));
    found.push(controls(".bz-shell-rail header"));
    act(() => resize(390, 844));
    act(() => press(container, '[role="tab"]', "Fleet"));
    found.push(controls(".bz-shell-rail header"));
    expect(found).toEqual([["+ Agent"], ["+ Agent"], ["+ Agent", "Keys"], ["+ Agent"]]);
  });

  it("opens the dialog from + Agent", () => {
    resize(1280, 800);
    const { container } = openShell("/settings", SCREENS, createElement(Headed), StartDialog);
    const before = starting();
    act(() => press(container, ".bz-shell-rail header button", "+ Agent"));
    expect([before, starting()]).toEqual([0, 1]);
  });

  it("opens the dialog from Go to", () => {
    resize(1280, 800);
    openShell("/settings", SCREENS, undefined, StartDialog);
    chord("KeyK", "K");
    pick("Start an agent");
    expect(starting()).toBe(1);
  });

  it("opens the dialog on the current project, from + Agent and from its key alike", () => {
    resize(1280, 800);
    const headed = createElement(Headed);
    const { container, fake } = openShell("/settings", SCREENS, headed, StartDialog);
    const add = () => act(() => press(container, ".bz-shell-rail header button", "+ Agent"));
    add();
    const found = [startingIn()];
    listOneAgent(fake);
    add();
    found.push(startingIn());
    chord("KeyK", "K");
    pick("Start an agent");
    found.push(startingIn());
    act(() => resize(390, 844));
    act(() => press(container, '[role="tab"]', "Fleet"));
    add();
    found.push(startingIn());
    expect(found).toEqual(["none", "lark", "lark", "lark"]);
  });

  it("opens the dialog on the open agent's project while all are shown, and else has it ask", () => {
    resize(1280, 800);
    const headed = createElement(Headed);
    const { container, fake } = openShell("/settings", SCREENS, headed, StartDialog);
    listOneAgent(fake);
    showAll(container);
    const add = () => act(() => press(container, ".bz-shell-rail header button", "+ Agent"));
    add();
    const found = [startingIn()];
    openPage({ name: "agent", id: wireId("agent", 1) });
    add();
    found.push(startingIn());
    openPage({ name: "settings" });
    chord("KeyK", "K");
    pick("Start an agent");
    expect([...found, startingIn()]).toEqual(["asks", "lark", "asks"]);
  });

  it("puts focus on the new agent's page once started, not back on + Agent", async () => {
    resize(1280, 800);
    const { container } = openShell("/settings", SCREENS, createElement(Headed), RealDialog);
    const opener = [...container.querySelectorAll("button")].find((b) => said(b) === "+ Agent");
    act(() => {
      opener?.focus();
      opener?.click();
    });
    act(() => press(document.body, "[role=dialog] button", "Go"));
    // React Aria gives focus back a frame after its dialog has gone.
    await act(() => new Promise((resolve) => setTimeout(resolve, 50)));
    expect([
      window.location.pathname,
      document.querySelector("[role=dialog]"),
      document.activeElement?.tagName,
    ]).toEqual(["/tasks", null, "MAIN"]);
  });
});

describe("the shell's layout", () => {
  it("sets the rail, the centre and Details side by side when large", () => {
    resize(1280, 800);
    const { container } = openShell("/tasks");
    expect(regions(container)).toEqual(["nav:Rail", "main:", "aside:Details"]);
  });

  it("opens Details over the screen, from its line, when expanded", () => {
    resize(1000, 800);
    const { container } = openShell("/tasks");
    const shown = [regions(container)];
    act(() => press(container, "main button", "Details"));
    shown.push(regions(container));
    expect(shown).toEqual([
      ["nav:Rail", "main:", "button:Details"],
      ["nav:Rail", "main:", "aside:Details"],
    ]);
  });

  it("puts the rail in a drawer, opened from the top bar, when medium", () => {
    resize(700, 800);
    const { container } = openShell("/tasks");
    const shown = [regions(container)];
    act(() => press(container, ".bz-shell-top button", "Fleet"));
    shown.push(regions(document.body).filter((region) => region === "nav:Rail"));
    expect(shown).toEqual([["button:Fleet", "main:", "button:Details"], ["nav:Rail"]]);
  });

  it("draws the lists it is handed in the rail, the drawer and a compact window's Fleet tab", () => {
    const lists = createElement("output", { className: "lists" }, "Shells");
    resize(1280, 800);
    openShell("/tasks", SCREENS, lists);
    const drawn = [inRail()];
    for (const root of roots.splice(0)) act(() => root.unmount());
    resize(700, 800);
    const medium = openShell("/tasks", SCREENS, lists);
    act(() => press(medium.container, ".bz-shell-top button", "Fleet"));
    drawn.push(inRail());
    for (const root of roots.splice(0)) act(() => root.unmount());
    resize(390, 844);
    const compact = openShell("/tasks", SCREENS, lists);
    act(() => press(compact.container, '[role="tab"]', "Fleet"));
    drawn.push(inRail());
    expect(drawn).toEqual(["Shells", "Shells", "Shells"]);
  });

  it("hides large's Details, and shows them again, by the one button on the screen's line", () => {
    resize(1280, 800);
    const { container } = openShell("/tasks");
    act(() => press(container, "main button", "Details"));
    const shown = [regions(container)];
    act(() => press(container, "main button", "Details"));
    shown.push(regions(container));
    expect(shown).toEqual([
      ["nav:Rail", "main:", "button:Details"],
      ["nav:Rail", "main:", "aside:Details"],
    ]);
  });

  it.each([
    ["beside", 1280, []],
    ["over", 1000, ["Details"]],
  ])(
    "hides Details %s the screen by their ×, and focus goes to their button",
    (_, width, first) => {
      resize(width, 800);
      const { container } = openShell("/tasks");
      for (const name of first) act(() => press(container, "main button", name));
      const wasOpen = inDetails() !== undefined;
      container.querySelector<HTMLElement>("aside")?.focus();
      act(() => container.querySelector<HTMLElement>("[aria-label='Hide Details']")?.click());
      expect([wasOpen, inDetails(), document.activeElement?.textContent]).toEqual([
        true,
        undefined,
        "Details",
      ]);
    },
  );

  it("shows one region at a time under tabs when compact, the screen first, beside its tabs", () => {
    resize(390, 844);
    const { container, centre } = openShell("/tasks");
    expect([regions(container), centre()]).toEqual([
      [
        "div:Regions",
        "div:Needs you",
        "div:Fleet",
        "div:Tasks",
        "div:Notebook",
        "main:",
        "button:Details",
      ],
      expect.stringContaining('{"name":"tasks"}'),
    ]);
  });

  it("keeps the last agent or shell in a compact window's tabs beside Tasks, to go back to", () => {
    resize(390, 844);
    const { container, centre } = openShell("/shells/s1");
    const tabs = () => [...container.querySelectorAll('[role="tab"]')].map((e) => said(e));
    act(() => navigate({ name: "agent", id: "a1" }));
    act(() => press(container, '[role="tab"]', "Tasks"));
    const shown = [[tabs(), centre()]];
    act(() => press(container, '[role="tab"]', "Agent"));
    shown.push([tabs(), centre()]);
    const all = ["Needs you", "Fleet", "Agent", "Tasks", "Notebook"];
    expect(shown).toEqual([
      [all, expect.stringContaining('{"name":"tasks"}')],
      [all, expect.stringContaining('{"name":"agent","id":"a1"}')],
    ]);
  });

  it("only moves focus by an arrow in a compact window's tabs, and opens Tasks on Enter", () => {
    resize(390, 844);
    const { container } = openShell("/agents/a1");
    act(() => container.querySelector<HTMLElement>('[role="tab"][aria-selected="true"]')?.focus());
    typed("ArrowRight");
    const byArrow = [document.activeElement?.textContent, window.location.pathname];
    typed("Enter");
    expect([byArrow, window.location.pathname]).toEqual([["Tasks", "/agents/a1"], "/tasks"]);
  });

  it("gives Settings the agent's place in a compact window's tabs while it is open", () => {
    resize(390, 844);
    const { container } = openShell("/agents/a1");
    act(() => navigate({ name: "settings" }));
    expect([...container.querySelectorAll('[role="tab"]')].map((e) => said(e))).toEqual([
      "Needs you",
      "Fleet",
      "Settings",
      "Tasks",
      "Notebook",
    ]);
  });

  it("goes from a task to the list by its own tab, and back to the task from another tab", () => {
    resize(390, 844);
    const { container, centre } = openShell("/tasks/t1");
    const shown = [container.querySelector('[role="tab"][aria-selected="true"]')?.textContent];
    act(() => press(container, '[role="tab"]', "Fleet"));
    act(() => press(container, '[role="tab"]', "Tasks"));
    shown.push(centre());
    act(() => press(container, '[role="tab"]', "Tasks"));
    expect([...shown, centre()]).toEqual([
      "Tasks",
      expect.stringContaining('{"name":"task","id":"t1"}'),
      expect.stringContaining('{"name":"tasks"}'),
    ]);
  });

  it("goes from a file to the notebook's first page by its own tab, and back to the file from another", () => {
    resize(390, 844);
    const { container, centre } = openShell("/notebook/tasks/LK-214/plan.md");
    const shown = [container.querySelector('[role="tab"][aria-selected="true"]')?.textContent];
    act(() => press(container, '[role="tab"]', "Fleet"));
    act(() => press(container, '[role="tab"]', "Notebook"));
    shown.push(centre());
    act(() => press(container, '[role="tab"]', "Notebook"));
    expect([...shown, centre()]).toEqual([
      "Notebook",
      expect.stringContaining('{"name":"notebook-file","path":"tasks/LK-214/plan.md"}'),
      expect.stringContaining('{"name":"notebook"}'),
    ]);
  });

  it("opens Details over a compact window's screen, and their × brings that back", () => {
    resize(390, 844);
    const { container } = openShell("/shells/a", SCREENS);
    const seen = () => {
      const aside = container.querySelector("aside");
      const button = container.querySelector(".bz-shell-screen button");
      return [aside?.matches("[data-over][data-full]"), button?.getAttribute("aria-pressed")];
    };
    const shown = [seen()];
    act(() => press(container, "main button", "Details"));
    shown.push(seen());
    act(() => press(container, "aside button", "Hide Details"));
    expect([...shown, seen()]).toEqual([
      [undefined, "false"],
      [true, "true"],
      [undefined, "false"],
    ]);
  });

  it("puts focus in the screen as Details closes over one that no longer opens it", () => {
    resize(390, 844);
    let button: ReactNode = createElement(DetailsButton);
    const { container } = openShell(
      "/agents/a",
      everywhere({ centre: () => button, details: named }),
    );
    act(() => press(container, "main button", "Details"));
    button = createElement("i");
    act(() => container.querySelector<HTMLElement>("aside button")?.focus());
    act(() => press(container, "aside button", "Hide Details"));
    expect(document.activeElement?.tagName).toBe("MAIN");
  });

  it("hands a screen with tabs its Details to draw as one, without a head, in a compact window alone", () => {
    resize(390, 844);
    const { container } = openShell("/agents/a", TABBED);
    const seen = () =>
      ["b", "section aside", ".bz-shell-details-head", ".bz-shell-line"].map(
        (at) => container.querySelector(at) !== null,
      );
    const shown = [seen()];
    act(() => press(container, "section button", "Details"));
    shown.push(seen());
    act(() => navigate({ name: "agent", id: "b" }));
    shown.push(seen());
    act(() => resize(1280, 800));
    expect([...shown, container.querySelector("section")]).toEqual([
      [true, false, false, false],
      [false, true, false, false],
      [true, false, false, false],
      null,
    ]);
  });

  it("picks a compact window's Details tab by its key, with focus in it, and goes back by the same", () => {
    resize(390, 844);
    const { container } = openShell("/agents/a", TABBED);
    act(() => container.querySelector<HTMLElement>("b")?.focus());
    chord("KeyB", "B", { alt: true });
    const seen = [document.activeElement?.tagName, container.querySelector("b")];
    chord("KeyB", "B", { alt: true });
    expect([...seen, container.querySelector("aside")]).toEqual(["ASIDE", null, null]);
  });

  it("offers a compact window's Details only from a screen that has them", () => {
    resize(390, 844);
    const plain = everywhere({ centre: () => createElement(DetailsButton) });
    expect(
      [SCREENS, plain].map(
        (screens) => openShell("/tasks", screens).container.querySelectorAll("main button").length,
      ),
    ).toEqual([1, 0]);
  });

  it("draws a screen's line over the screen and Details, a compact window's too", () => {
    resize(1280, 800);
    const props = { theme: "dark" as const, children: "lark-3" };
    const line = createElement(ScreenLine, props);
    openShell("/agents/a", everywhere({ centre: () => line, details: named }));
    const seen = [1280, 1000, 700, 390].map((width) => {
      act(() => resize(width, 844));
      return document.querySelector("main [data-terminal]")?.parentElement?.className;
    });
    const over = "bz-shell-line";
    expect(seen).toEqual([over, over, over, over]);
  });

  it("shows an agent's terminal again after its Details, a move away and a move back", () => {
    resize(390, 844);
    const { container } = openShell("/agents/a", SCREENS);
    act(() => press(container, "main button", "Details"));
    const shown = [container.querySelector("aside") !== null];
    act(() => navigate({ name: "agent", id: "b" }));
    act(() => navigate({ name: "agent", id: "a" }));
    shown.push(container.querySelector("aside") !== null);
    expect(shown).toEqual([true, false]);
  });

  it.each(["Needs you", "Fleet"])(
    "shows a compact window's screen again when it is opened from the %s tab",
    (tab) => {
      resize(400, 800);
      const { container } = openShell("/agents/a1", TERMINALS);
      const terminals = () => container.querySelectorAll(".terminal-host").length;
      const shown = [terminals()];
      act(() => press(container, '[role="tab"]', tab));
      shown.push(terminals());
      act(() => navigate({ name: "agent", id: "a1" }));
      expect([...shown, terminals()]).toEqual([1, 0, 1]);
    },
  );

  it("doesn't cover the screen when a compact window showing Details grows", () => {
    resize(390, 844);
    const { container } = openShell("/agents/a", SCREENS);
    act(() => press(container, "main button", "Details"));
    const shown = [container.querySelector("aside") !== null];
    act(() => resize(1000, 800));
    shown.push(document.querySelector("aside") !== null);
    expect(shown).toEqual([true, false]);
  });

  it("counts what needs the person on a compact window's tab, on every screen, and no nothing", () => {
    resize(390, 844);
    const { container, fake } = openShell("/agents/a");
    const count = (openCount: number) => {
      openNeeds(fake, openCount);
      return container.querySelector('[role="tab"]')?.textContent;
    };
    const seen = [count(2)];
    act(() => navigate({ name: "settings" }));
    seen.push(count(3), count(0));
    expect(seen).toEqual(["Needs you 2", "Needs you 3", "Needs you"]);
  });

  it("keeps the fleet's drawer closed after a move away and a move back", () => {
    resize(700, 800);
    const { container } = openShell("/agents/a");
    act(() => press(container, ".bz-shell-top button", "Fleet"));
    const shown = [document.querySelector(".bz-shell-rail") !== null];
    act(() => navigate({ name: "agent", id: "b" }));
    act(() => navigate({ name: "agent", id: "a" }));
    shown.push(document.querySelector(".sheet:not([data-exiting]) .bz-shell-rail") !== null);
    expect(shown).toEqual([true, false]);
  });

  it("hands Details the route the page is at, beside the screen and over it", () => {
    resize(1280, 800);
    const { container } = openShell("/agents/a");
    const shown = [inDetails()];
    act(() => navigate({ name: "agent", id: "b" }));
    shown.push(inDetails());
    act(() => resize(1000, 800));
    act(() => press(container, "main button", "Details"));
    shown.push(inDetails());
    expect(shown).toEqual([
      '{"name":"agent","id":"a"}',
      '{"name":"agent","id":"b"}',
      '{"name":"agent","id":"b"}',
    ]);
  });

  it("draws no Details, and no button for one, at any size for a screen without any", () => {
    const widths = [1280, 1000, 700, 390];
    const { container } = openShell("/tasks", PLAIN);
    const found = widths.map((width) => {
      act(() => resize(width, 800));
      return regions(container).filter((region) => region.endsWith(":Details"));
    });
    expect(found).toEqual([[], [], [], []]);
  });

  it("draws no rail or button for one at any size with a top bar, for a screen without it", () => {
    const { container } = openShell("/settings", RAIL_LESS);
    const found = [1280, 1000, 700].map((width) => {
      act(() => resize(width, 800));
      const frame = container.querySelector<HTMLElement>(".bz-shell");
      return [regions(container), frame?.dataset["rail"]];
    });
    expect(found).toEqual(Array.from({ length: 3 }, () => [["main:"], "hidden"]));
  });

  it("has the rail again, shown or hidden as it was, on leaving a screen without it", () => {
    resize(1280, 800);
    const { container } = openShell("/tasks", RAIL_LESS);
    const visit = () => {
      act(() => navigate({ name: "settings" }));
      const there = regions(container);
      act(() => navigate({ name: "tasks" }));
      return [there, regions(container)];
    };
    const shown = [visit()];
    chord("KeyB", "B");
    shown.push(visit());
    expect(shown).toEqual([
      [["main:"], ["nav:Rail", "main:"]],
      [["main:"], ["button:Fleet", "main:"]],
    ]);
  });

  it("gives focus in large's Details to their button as it hides them, and leaves it elsewhere", () => {
    resize(1280, 800);
    const { container } = openShell("/tasks");
    const seen = [".bz-shell-rail", ".bz-shell-details"].map((at) => {
      act(() => container.querySelector<HTMLElement>(at)?.focus());
      act(() => press(container, "main button", "Details"));
      const { activeElement } = document;
      act(() => press(container, "main button", "Details"));
      return [activeElement?.tagName, said(activeElement)];
    });
    expect(seen).toEqual([
      ["NAV", ""],
      ["BUTTON", "Details"],
    ]);
  });

  it("keeps large's Details hidden across a move and a change of class and back", () => {
    resize(1280, 800);
    const { container } = openShell("/tasks");
    act(() => press(container, "main button", "Details"));
    act(() => navigate({ name: "settings" }));
    act(() => resize(1000, 800));
    act(() => resize(1280, 800));
    expect(regions(container)).toEqual(["nav:Rail", "main:", "button:Details"]);
  });

  it.each([
    ["beside", 1280, []],
    ["with just the room beside", 1190, ["Details"]],
  ])("gives Details %s the screen the whole room, and their own size back", (_, width, opens) => {
    resize(width, 800);
    const { container } = openShell("/tasks");
    for (const name of opens) act(() => press(container, "main button", name));
    const isFull = () => container.querySelector("aside")?.matches("[data-full]");
    const seen = [isFull()];
    for (const name of ["Full size", "Back to its size"]) {
      act(() => container.querySelector<HTMLElement>(`[aria-label='${name}']`)?.click());
      seen.push(isFull());
    }
    expect(seen).toEqual([false, true, false]);
  });

  it("gives Details with no room beside the screen all of it, and no other size", () => {
    resize(1000, 800);
    const { container } = openShell("/tasks");
    act(() => press(container, "main button", "Details"));
    const corner = [...container.querySelectorAll("aside .panel-corner button")];
    expect([
      container.querySelector("aside")?.matches("[data-full]"),
      corner.map((button) => button.getAttribute("aria-label")),
    ]).toEqual([true, ["Hide Details"]]);
  });

  it("has Details beside the screen of an upright iPad once they are asked for", () => {
    vi.stubGlobal("matchMedia", (query: string) => ({ matches: query.includes("coarse") }));
    resize(834, 1194);
    const { container } = openShell("/tasks");
    const seen = [container.querySelector("aside") !== null];
    act(() => press(container, "main button", "Details"));
    seen.push(container.querySelector("aside")?.matches("[data-full]") === false);
    expect([seen, detailsWidth()]).toEqual([[false, true], "372"]);
  });

  it("brings the next screen's terminal in view from under Details at full size", () => {
    const container = openBeside(1280, { details: true });
    act(() => container.querySelector<HTMLElement>("[aria-label='Full size']")?.click());
    const full = () => container.querySelector("aside[data-full]") !== null;
    const seen = [full()];
    act(() => navigate({ name: "agent", id: "a2" }));
    expect([...seen, full(), inDetails() !== undefined]).toEqual([true, false, true]);
  });

  describe("with a file open in an agent's Details", () => {
    const AGENT = { name: "agent", id: "a1" } as const;
    const FILE = { ...AGENT, file: "x.md" };
    const at = "/agents/a1/files/x.md";

    it.each([
      [390, "full"],
      [700, "full"],
      [1000, "full"],
      [1280, "own"],
    ])("shows it at its address, however come by, %i wide", (width, shown) => {
      resize(width, 800);
      openShell(at, TERMINALS);
      const seen = [besideNow()];
      act(() => navigate({ name: "tasks" }));
      act(() => navigate(FILE));
      seen.push(besideNow());
      act(() => navigate({ name: "agent", id: "a2" }));
      byHistory(at);
      expect([...seen, besideNow()]).toEqual([
        [shown, at],
        [shown, at],
        [shown, at],
      ]);
    });

    it.each([
      [700, null, "/agents/a1"],
      [1280, "own", at],
    ])(
      "keeps full size as one opens and closes, but not for the agent asked for, %i wide",
      (width, asked, address) => {
        const container = openBeside(width, { details: true });
        pressMark(container, "Full size");
        const steps = [
          () => act(() => navigateWithin(FILE)),
          () => act(() => navigateWithin(AGENT)),
          () => byHistory(at),
          () => byHistory("/agents/a1"),
          () => act(() => navigateWithin(FILE)),
        ];
        const sizes = steps.map((step) => {
          step();
          return besideNow()[0];
        });
        expect(sizes).toEqual(steps.map(() => "full"));
        act(() => navigate(AGENT));
        expect(besideNow()).toEqual([asked, address]);
      },
    );

    it.each([
      [700, "full"],
      [1280, "own"],
    ])("leaves its address as Details are hidden, %i wide", (width, shown) => {
      resize(width, 800);
      openShell(at, TERMINALS);
      flipDetails();
      const hidden = besideNow();
      byHistory(at);
      expect([hidden, besideNow()]).toEqual([
        [null, "/agents/a1"],
        [shown, at],
      ]);
    });

    it.each([
      [390, "full"],
      [700, "full"],
      [1000, "full"],
      [1280, "own"],
    ])("goes where the person goes from it, and not back to its agent, %i wide", (width, shown) => {
      resize(width, 800);
      openShell(at, TERMINALS);
      act(() => navigate({ name: "agent", id: "a2", file: "y.md" }));
      const other = besideNow();
      act(() => navigate({ name: "tasks" }));
      expect([other, window.location.pathname]).toEqual([
        [shown, "/agents/a2/files/y.md"],
        "/tasks",
      ]);
    });

    it("leaves its address as Escape brings the terminal it covers back, and not where it covers none", () => {
      const paths = [1000, 1280].map((width) => {
        resize(width, 800);
        const { container } = openShell(at, TERMINALS);
        act(() => container.querySelector<HTMLElement>("aside")?.focus());
        pressKey("Escape");
        return place();
      });
      expect(paths).toEqual([
        ["/agents/a1", true],
        [at, true],
      ]);
    });

    it.each([
      { on: "the agent", route: AGENT },
      { on: "a file of it", route: FILE },
    ])("brings the terminal from under Details at full size on Escape, on $on", ({ route }) => {
      openBeside(1280, { details: true });
      act(() => navigateWithin(route));
      pressMark(document.body, "Full size");
      act(() => document.querySelector<HTMLElement>("aside")?.focus());
      const before = besideNow()[0];
      pressKey("Escape");
      expect([before, besideNow()[0], place()[1]]).toEqual(["full", "own", true]);
    });

    it("leaves its address as a phone's Details close, and stays in them on the way back from it", () => {
      resize(390, 844);
      openShell(at, SCREENS);
      flipDetails();
      const closed = besideNow();
      byHistory(at);
      act(() => navigateWithin(AGENT));
      expect([closed, besideNow()]).toEqual([
        [null, "/agents/a1"],
        ["full", "/agents/a1"],
      ]);
    });

    it("is seen as the person comes back to it, over Shells at full size", () => {
      resize(1280, 800);
      const { container } = openShell(at, {
        ...TERMINALS,
        agent: { ...TERMINALS.agent, centre: () => createElement(Filling) },
      });
      const covering = () => container.querySelector("mark")?.textContent;
      act(() => navigateWithin(AGENT));
      act(() => press(container, "button", "Fill"));
      const before = covering();
      byHistory(at);
      expect([before, covering(), besideNow()]).toEqual(["shells", "none", ["own", at]]);
    });

    it.each([
      { width: 390, come: [null, "/agents/a1"], shown: ["full", at] },
      { width: 1000, come: [null, "/agents/a1"], shown: ["full", at] },
      { width: 1280, come: ["own", at], shown: [null, "/agents/a1"] },
    ])(
      "is there again as its agent is come back to, the terminal in view and typed in, $width wide",
      async ({ width, come, shown }) => {
        const stop = followOpenFiles();
        resize(width, 800);
        openShell("/tasks", TERMINALS);
        act(() => navigate(FILE));
        act(() => navigate({ name: "tasks" }));
        act(() => navigate(AGENT));
        await act(async () => {});
        const seen = [besideNow(), place()[1]];
        flipDetails();
        stop();
        expect([...seen, besideNow()]).toEqual([come, true, shown]);
      },
    );

    it("keeps its address while a narrower window has no room for it, and shows it once there is", () => {
      resize(1280, 800);
      openShell(at, SCREENS);
      const shown = [1000, 1280, 390].map((width) => {
        act(() => resize(width, 800));
        return besideNow();
      });
      expect(shown).toEqual([
        [null, at],
        ["own", at],
        ["full", at],
      ]);
    });
  });

  it("follows the window as it changes class", () => {
    resize(1280, 800);
    const { container } = openShell("/tasks");
    const seen = [regions(container).length];
    act(() => resize(390, 844));
    seen.push(regions(container).length);
    act(() => resize(1280, 400));
    seen.push(regions(container).length);
    expect(seen).toEqual([3, 7, 7]);
  });
});

/** Presses a chord with Mod off a Mac, where Mod is Ctrl with Shift, as the browser sends it. */
function chord(code: string, key: string, held: { alt?: boolean } = {}) {
  const init = { code, key, ctrlKey: true, shiftKey: true, altKey: held.alt === true };
  act(() => {
    window.dispatchEvent(
      new KeyboardEvent("keydown", { ...init, bubbles: true, cancelable: true }),
    );
  });
}

/** Presses Alt+K, or holds it down for one more. */
function pressAltK(repeat: boolean) {
  const init = { code: "KeyK", key: "k", altKey: true, repeat, cancelable: true };
  act(() => void window.dispatchEvent(new KeyboardEvent("keydown", init)));
}

/** Presses the key `name` alone where focus is, or at `element`. */
function pressKey(name: string, element: Element | null = document.activeElement) {
  const init = { key: name, code: "", bubbles: true, cancelable: true };
  act(() => void element?.dispatchEvent(new KeyboardEvent("keydown", init)));
}

/** Presses and lets go of a key where the focus is. */
const typed = (key: string) => {
  for (const type of ["keydown", "keyup"]) {
    const event = new KeyboardEvent(type, { key, code: key, bubbles: true, cancelable: true });
    act(() => {
      document.activeElement?.dispatchEvent(event);
    });
  }
};

/** A terminal, as far as focus goes. */
const terminal = (route: Route) => {
  const id = "id" in route ? route.id : "";
  return createElement(
    "div",
    { className: "agent-room", "data-agent": id },
    createElement(
      "div",
      { className: "docked-room-main" },
      createElement(
        "div",
        { className: "terminal-host", "data-terminal-id": id },
        createElement("textarea", { className: "xterm-helper-textarea" }),
      ),
    ),
  );
};

/** How many dialogs are open, leaving out one going as it closes. */
const dialogs = () => document.querySelectorAll("[role=dialog]:not([data-exiting] *)").length;

/** Screens whose agents and shells draw a terminal. */
const TERMINALS: Screens = {
  ...SCREENS,
  agent: { centre: terminal, details: named },
  shell: { centre: terminal, details: named },
};

/** The page's path, and whether focus is in a terminal. */
const place = () => [
  window.location.pathname,
  document.activeElement?.classList.contains("xterm-helper-textarea"),
];

/** Presses the button in `container` that only a mark is on, by its name. */
const pressMark = (container: Element, name: string) =>
  act(() => container.querySelector<HTMLElement>(`[aria-label='${name}']`)?.click());
/** Whether Details are seen, at full size or not, and the page's path. */
const besideNow = () => {
  const aside = document.querySelector("aside");
  return [aside && (aside.matches("[data-full]") ? "full" : "own"), window.location.pathname];
};
/** The browser's own move to `path`. */
const byHistory = (path: string) =>
  act(() => {
    window.history.replaceState(null, "", path);
    window.dispatchEvent(new PopStateEvent("popstate"));
  });

/** Shows or hides Details by their key. */
const flipDetails = () => chord("KeyB", "B", { alt: true });

/** Opens an agent's terminal in a window of `width`, with its Details shown or not. */
function openBeside(width: number, { details }: { details: boolean }) {
  resize(width, 800);
  const { container } = openShell("/agents/a1", TERMINALS);
  if ((container.querySelector("aside") !== null) !== details) flipDetails();
  return container;
}

/** Whether Details are shown and the terminal typed in, after each of a run of steps. */
function flipping(width: number) {
  const container = openBeside(width, { details: false });
  const details = () => container.querySelector<HTMLElement>("aside");
  act(() => container.querySelector("textarea")?.focus());
  const enter = () => act(() => details()?.focus());
  return [flipDetails, flipDetails, flipDetails, enter, flipDetails].map((step) => {
    step();
    return [details() !== null, place()[1]];
  });
}

/** The titles of the sheets open in the page, leaving out one sliding away as it closes. */
const sheets = () =>
  [...document.querySelectorAll(".sheet:not([data-exiting]) [role=dialog]")].map(
    (dialog) =>
      document.getElementById(dialog.getAttribute("aria-labelledby") ?? "")?.textContent ?? "",
  );

/** The rows Go to lists, by label, or null while it is closed. */
const goTo = () => {
  const palette = document.querySelector(".command-palette:not([data-exiting])");
  return palette === null
    ? null
    : [...palette.querySelectorAll(".command-palette-label")].map(
        (label) => (label.querySelector("[aria-hidden]") ?? label).textContent,
      );
};

/** Picks Go to's row labelled `label`, as a press on it does. */
function pick(label: string) {
  const row = [...document.querySelectorAll<HTMLElement>("[role=menuitem]")].find(
    (item) => item.querySelector(".command-palette-label")?.textContent === label,
  );
  act(() => row?.click());
}

/** The landmarks named `name` anywhere in the page, a sheet's included. */
const anywhere = (name: string) => regions(document.body).filter((region) => region === name);

describe("a whole-page message in the shell", () => {
  /** Tasks with its Details beside it, and Settings, which is but a message. */
  const MIXED: Screens = {
    ...SCREENS,
    settings: { centre: () => createElement(Message), details: named },
  };

  it.each([
    ["beside it", 1280, "aside:Details"],
    ["over it", 1000, "button:Details"],
  ])("has no Details %s, nor a way to them, and the next screen has its own", (_, width, way) => {
    resize(width, 800);
    const { container } = openShell("/settings", MIXED);
    chord("KeyB", "B", { alt: true });
    const seen = [[...regions(container), ...anywhere("aside:Details")]];
    act(() => navigate({ name: "tasks" }));
    seen.push(regions(container));
    expect(seen).toEqual([
      ["nav:Rail", "main:"],
      ["nav:Rail", "main:", way],
    ]);
  });

  it("is gone back to on a phone from Details that have nothing left to show", () => {
    resize(390, 844);
    const { container } = openShell("/tasks", {
      ...SCREENS,
      tasks: { ...SCREENS.tasks, details: () => createElement(Going) },
    });
    act(() => press(container, "main button", "Details"));
    const seen = [container.querySelector("aside") !== null];
    act(() => press(container, ".bz-shell-details-body button", "Go"));
    seen.push(container.querySelector("aside") !== null);
    expect(seen).toEqual([true, false]);
  });

  it("leads from an address of nothing to Needs you, or on a phone to Fleet", () => {
    const ways = [1280, 390].map((width) => {
      resize(width, 844);
      const out = createElement(PageMessage, { title: "Nothing." }, createElement(WayOut));
      const { container } = openShell("/tasks", everywhere({ centre: () => out }));
      return [...container.querySelectorAll("main :is(a, button)")].map((e) => e.textContent);
    });
    expect(ways).toEqual([["Go to Needs you"], ["Go to Fleet"]]);
  });
});

/** What the Notebook's key is called. */
const FIND = "Find a file in the Notebook";

/** Screens that each have a search field with the screen's name typed in it. */
const SEARCHED = everywhere({
  centre: ({ name }) =>
    createElement(
      "section",
      { key: name, className: "list-page", "data-page": name },
      createElement("input", { className: "search-input", defaultValue: name }),
    ),
});

/** What is picked in the field that has the cursor; undefined where none has. */
function pickedText(): string | undefined {
  const field = document.activeElement;
  if (!(field instanceof HTMLInputElement)) return undefined;
  return field.value.slice(field.selectionStart ?? 0, field.selectionEnd ?? 0);
}

describe("the shell's keys", () => {
  it("goes to Needs you on Mod+I", () => {
    openShell("/tasks");
    chord("KeyI", "I");
    expect(window.location.pathname).toBe("/needs-you");
  });

  it("goes to Settings from Go to, which has no key of its own", () => {
    resize(390, 844);
    openShell("/tasks");
    chord("KeyK", "K");
    pick("Settings");
    expect(window.location.pathname).toBe("/settings");
  });

  it("goes to Tasks on Mod+O", () => {
    openShell("/needs-you");
    chord("KeyO", "O");
    expect(window.location.pathname).toBe("/tasks");
  });

  it("opens the Notebook on Mod+P with the cursor in its search field, over what is typed there", async () => {
    openShell("/tasks", SEARCHED);
    chord("KeyP", "P");
    await act(async () => {});
    expect([window.location.pathname, pickedText()]).toEqual(["/notebook", "notebook"]);
  });

  it("puts the cursor in Tasks' search field on Mod+O alone, from another page and on Tasks already", async () => {
    resize(1280, 800);
    const { container } = openShell("/needs-you", SEARCHED);
    act(() => container.querySelector<HTMLElement>(".bz-shell-top a[href='/tasks']")?.click());
    await act(async () => {});
    const seen = [[window.location.pathname, pickedText()]];
    chord("KeyO", "O");
    await act(async () => {});
    seen.push([window.location.pathname, pickedText()]);
    act(() => navigate({ name: "needs-you" }));
    chord("KeyO", "O");
    await act(async () => {});
    seen.push([window.location.pathname, pickedText()]);
    expect(seen).toEqual([
      ["/tasks", undefined],
      ["/tasks", "tasks"],
      ["/tasks", "tasks"],
    ]);
  });

  it("opens Tasks from Go to with the cursor in its field, but not by hand", async () => {
    let pointer = "(pointer: coarse)";
    vi.stubGlobal("matchMedia", (query: string) => ({
      matches: query === pointer,
      addEventListener: () => undefined,
      removeEventListener: () => undefined,
    }));
    openShell("/needs-you", SEARCHED);
    const seen: unknown[] = [];
    for (pointer of ["(pointer: coarse)", "(pointer: fine)"]) {
      act(() => navigate({ name: "needs-you" }));
      chord("KeyK", "K");
      pick("Tasks");
      await act(async () => {});
      seen.push([window.location.pathname, pickedText()]);
    }
    expect(seen).toEqual([
      ["/tasks", undefined],
      ["/tasks", "tasks"],
    ]);
  });

  it.each([
    ["with a mouse, with the cursor in its field", "(pointer: fine)", "notebook"],
    ["by hand, without it, which would bring up a keyboard", "(pointer: coarse)", undefined],
  ])("opens the Notebook from Go to %s", async (_, pointer, picked) => {
    vi.stubGlobal("matchMedia", (query: string) => ({
      matches: query === pointer,
      addEventListener: () => undefined,
      removeEventListener: () => undefined,
    }));
    openShell("/tasks", SEARCHED);
    chord("KeyK", "K");
    pick(FIND);
    await act(async () => {});
    expect([window.location.pathname, pickedText()]).toEqual(["/notebook", picked]);
  });

  it("hides the rail on Mod+B where it is a panel, and shows it again", () => {
    resize(1280, 800);
    const { container } = openShell("/tasks");
    chord("KeyB", "B");
    const shown = [regions(container)];
    chord("KeyB", "B");
    shown.push(regions(container));
    expect(shown).toEqual([
      ["button:Fleet", "main:", "aside:Details"],
      ["nav:Rail", "main:", "aside:Details"],
    ]);
  });

  it("does nothing on Mod+B on a screen without the rail, a hidden one staying so after it", () => {
    resize(1280, 800);
    const { container } = openShell("/tasks", RAIL_LESS);
    chord("KeyB", "B");
    act(() => navigate({ name: "settings" }));
    chord("KeyB", "B");
    const found = [regions(container)];
    act(() => navigate({ name: "tasks" }));
    found.push(regions(container));
    expect(found).toEqual([["main:"], ["button:Fleet", "main:"]]);
  });

  it("shows a hidden rail again from the top bar", () => {
    resize(1000, 800);
    const { container } = openShell("/tasks");
    chord("KeyB", "B");
    act(() => press(container, ".bz-shell-top button", "Fleet"));
    expect(regions(container)).toEqual(["nav:Rail", "main:", "button:Details"]);
  });

  it("opens the fleet's drawer on Mod+B when medium", () => {
    resize(700, 800);
    openShell("/tasks");
    chord("KeyB", "B");
    expect(anywhere("nav:Rail")).toEqual(["nav:Rail"]);
  });

  it("hides large's Details on Mod+Alt+B, and opens them over the screen below large", () => {
    resize(1280, 800);
    const { container } = openShell("/tasks");
    chord("KeyB", "B", { alt: true });
    const shown = [regions(container)];
    act(() => resize(1000, 800));
    chord("KeyB", "B", { alt: true });
    shown.push(anywhere("aside:Details"));
    expect(shown).toEqual([["nav:Rail", "main:", "button:Details"], ["aside:Details"]]);
  });

  it("moves focus to what shows a region a key hid with focus in it, and leaves it otherwise", () => {
    resize(1280, 800);
    const { container } = openShell("/tasks");
    act(() => container.querySelector<HTMLElement>(".bz-shell-rail")?.focus());
    chord("KeyB", "B");
    const focused = [said(document.activeElement)];
    chord("KeyB", "B", { alt: true });
    focused.push(said(document.activeElement));
    expect(focused).toEqual(["Fleet", "Fleet"]);
  });

  it("opens the next agent on Mod+↓ with the rail hidden", () => {
    resize(1280, 800);
    const { fake } = openShell("/tasks");
    chord("KeyB", "B");
    listOneAgent(fake);
    chord("ArrowDown", "ArrowDown");
    expect(window.location.pathname).toBe(`/agents/${wireId("agent", 1)}`);
  });

  it("closes the drawer and the list on the key that opened each", () => {
    resize(700, 800);
    openShell("/tasks");
    const seen: string[][] = [];
    chord("KeyB", "B");
    seen.push(sheets());
    chord("KeyB", "B");
    seen.push(sheets());
    chord("Slash", "?");
    seen.push(sheets());
    chord("Slash", "?");
    seen.push(sheets());
    expect(seen).toEqual([["Fleet"], [], ["Keyboard shortcuts"], []]);
  });

  it("leaves focus on the Fleet button for the list opened from the drawer to give back", () => {
    resize(700, 800);
    const { container } = openShell("/tasks", SCREENS, createElement(Headed));
    act(() => press(container, ".bz-shell-top button", "Fleet"));
    act(() => press(document.body, ".bz-shell-rail button", "Keys"));
    expect([said(document.activeElement), sheets()]).toEqual(["Fleet", ["Keyboard shortcuts"]]);
  });

  it("leaves the fleet's key to a modal over it once its drawer is no longer drawn", () => {
    resize(700, 800);
    const { container } = openShell("/tasks");
    chord("KeyB", "B");
    act(() => resize(1280, 800));
    chord("Slash", "?");
    // React Aria hides the page's root behind the list in a browser, not in happy-dom.
    container.setAttribute("aria-hidden", "true");
    chord("KeyB", "B");
    expect([regions(container)[0], sheets()]).toEqual(["nav:Rail", ["Keyboard shortcuts"]]);
  });

  it("gives focus back to the Fleet button once Mod+B closes the drawer it opened", () => {
    resize(700, 800);
    openShell("/tasks");
    chord("KeyB", "B");
    // The drawer takes focus in a browser, not in happy-dom.
    act(() => document.querySelector<HTMLElement>(".bz-shell-rail")?.focus());
    chord("KeyB", "B");
    expect(said(document.activeElement)).toBe("Fleet");
  });

  it("opens Go to on Mod+K, and closes it on the same key", () => {
    openShell("/tasks");
    chord("KeyK", "K");
    const opened = goTo();
    chord("KeyK", "K");
    expect([opened?.length, goTo()]).toEqual([6, null]);
  });

  it("opens Go to on Alt+K in the desktop window on Linux, once while held, and closes it on it", () => {
    vi.spyOn(navigator, "userAgent", "get").mockReturnValue("X11; Linux x86_64 Electron/45.8.2");
    const { container } = openShell("/tasks");
    const button = [...container.querySelectorAll(".bz-shell-top button")].find((b) =>
      b.textContent.startsWith("Go to"),
    );
    expect(button?.textContent).toContain("Alt+K");
    const opened = [false, true, true, false].map((repeat) => {
      pressAltK(repeat);
      return goTo() !== null;
    });
    expect(opened).toEqual([true, true, true, false]);
  });

  it("opens Go to from the top bar's Go to button", () => {
    const { container } = openShell("/tasks");
    act(() => press(container, ".bz-shell-top button", "Go to"));
    expect(goTo()).toContain("Keyboard shortcuts");
  });

  it("gives focus back to the top bar's Go to button once a pick after its press closes Go to", () => {
    resize(1280, 800);
    const { container } = openShell("/tasks");
    act(() => container.querySelector<HTMLElement>(".bz-shell-rail")?.focus());
    chord("Slash", "?");
    chord("Slash", "?");
    const button = [...container.querySelectorAll<HTMLElement>(".bz-shell-top button")].find(
      (b) => said(b) === "Go to",
    );
    // A press focuses the button in a browser, not in happy-dom.
    act(() => button?.focus());
    act(() => button?.click());
    pick("Show or hide Details");
    expect([goTo(), said(document.activeElement)]).toEqual([null, "Go to"]);
  });

  it("drops from Go to an action the window stops being able to do while it is open", () => {
    resize(1280, 800);
    openShell("/tasks", PLAIN);
    chord("KeyK", "K");
    const large = goTo();
    act(() => resize(390, 844));
    expect([large?.includes("Show or hide the fleet"), goTo()]).toEqual([
      true,
      ["Needs you", "Tasks", FIND, "Keyboard shortcuts", "Settings", "Spending"],
    ]);
  });

  it("lists in Go to only the actions the window's size can do now", () => {
    resize(390, 844);
    openShell("/tasks", PLAIN);
    chord("KeyK", "K");
    expect(goTo()).toEqual([
      "Needs you",
      "Tasks",
      FIND,
      "Keyboard shortcuts",
      "Settings",
      "Spending",
    ]);
  });

  it("leaves Details' action out of Go to on a screen without any", () => {
    resize(1280, 800);
    openShell("/tasks", PLAIN);
    chord("KeyK", "K");
    const listed = goTo();
    expect([
      listed?.includes("Show or hide the fleet"),
      listed?.includes("Show or hide Details"),
    ]).toEqual([true, false]);
  });

  it("does an action picked in Go to as its key does, once Go to has closed", () => {
    openShell("/tasks");
    chord("KeyK", "K");
    pick("Keyboard shortcuts");
    expect([goTo(), sheets()]).toEqual([null, ["Keyboard shortcuts"]]);
  });

  it("finds in Go to the agents the daemon lists", () => {
    const { fake } = openShell("/tasks");
    chord("KeyK", "K");
    listOneAgent(fake);
    expect(goTo()).toContain("@lark-3");
  });

  it("goes where a row picked in Go to leads", () => {
    openShell("/tasks");
    chord("KeyK", "K");
    pick("Needs you");
    expect([goTo(), window.location.pathname]).toEqual([null, "/needs-you"]);
  });

  it("opens the shortcut list on Mod+/", () => {
    openShell("/tasks");
    chord("Slash", "?");
    expect(sheets()).toEqual(["Keyboard shortcuts"]);
  });

  it("offers no other platform's keys in the shortcut list", () => {
    resize(1280, 800);
    openShell("/tasks");
    chord("Slash", "?");
    expect([sheets(), document.querySelectorAll(".sheet [role=radiogroup]").length]).toEqual([
      ["Keyboard shortcuts"],
      0,
    ]);
  });

  it("opens the shortcut list from the top bar's Keys button", () => {
    const { container } = openShell("/tasks");
    act(() => press(container, ".bz-shell-top button", "Keys"));
    expect(sheets()).toEqual(["Keyboard shortcuts"]);
  });

  it.each([
    { code: "KeyK", key: "K", button: "Go to" },
    { code: "Slash", key: "?", button: "Keys" },
  ])(
    "gives focus to the top bar's $button button once the key that opened its overlay closes it",
    ({ code, key, button }) => {
      resize(700, 800);
      openShell("/tasks");
      chord(code, key);
      chord(code, key);
      expect(said(document.activeElement)).toBe(button);
    },
  );
});

describe("the page's own keys", () => {
  it("goes nowhere on G then N, or on G then T", () => {
    openShell("/settings");
    const seen = ["n", "t"].map((key) => {
      pressKey("g");
      pressKey(key);
      return window.location.pathname;
    });
    expect(seen).toEqual(["/settings", "/settings"]);
  });

  it("puts focus in the page's terminal on Escape from the rail", () => {
    resize(1280, 800);
    const { container } = openShell("/agents/a1", TERMINALS);
    act(() => container.querySelector<HTMLElement>('nav[aria-label="Rail"]')?.focus());
    const before = place();
    pressKey("Escape");
    expect([before, place()]).toEqual([
      ["/agents/a1", false],
      ["/agents/a1", true],
    ]);
  });

  it("goes back on Escape to the agent last shown, and does nothing before one is", async () => {
    const { fake } = openShell("/tasks", TERMINALS);
    listOneAgent(fake);
    pressKey("Escape");
    const seen = [place()];
    act(() => navigate({ name: "agent", id: wireId("agent", 1) }));
    act(() => navigate({ name: "needs-you" }));
    pressKey("Escape");
    await act(async () => {});
    seen.push(place());
    expect(seen).toEqual([
      ["/tasks", false],
      [`/agents/${wireId("agent", 1)}`, true],
    ]);
  });

  it("goes back on Escape to the terminal of the agent last shown, not to the file open beside it", async () => {
    const { fake } = openShell("/tasks", TERMINALS);
    listOneAgent(fake);
    act(() => navigate({ name: "agent", id: wireId("agent", 1), file: "x.md" }));
    const left = window.location.pathname;
    act(() => navigate({ name: "needs-you" }));
    pressKey("Escape");
    await act(async () => {});
    const agent = `/agents/${wireId("agent", 1)}`;
    expect([left, ...place()]).toEqual([`${agent}/files/x.md`, agent, true]);
  });

  it("shows a compact window's screen again on Escape from its Fleet tab", async () => {
    resize(400, 800);
    const { container } = openShell("/agents/a1", TERMINALS);
    act(() => press(container, '[role="tab"]', "Fleet"));
    const before = container.querySelector(".terminal-host");
    pressKey("Escape", container.querySelector('nav[aria-label="Rail"]'));
    await act(async () => {});
    expect([before, place()]).toEqual([null, ["/agents/a1", true]]);
  });

  it("closes medium's drawer and goes to the terminal on one Escape", async () => {
    resize(700, 800);
    openShell("/agents/a1", TERMINALS);
    chord("KeyB", "B");
    const before = sheets();
    pressKey("Escape", document.querySelector(".sheet [role=dialog]"));
    await act(async () => {});
    expect([before, sheets(), place()]).toEqual([["Fleet"], [], ["/agents/a1", true]]);
  });

  it.each([1190, 1280])(
    "leaves typing in the terminal as Details open and close, and gives it back from in them, %i wide",
    (width) => {
      expect(flipping(width)).toEqual([
        [true, true],
        [false, true],
        [true, true],
        [true, false],
        [false, true],
      ]);
    },
  );

  it.each([700, 1000])(
    "takes focus into Details from a terminal they cover, and gives it back as they close, %i wide",
    (width) => {
      expect(flipping(width)).toEqual([
        [true, false],
        [false, true],
        [true, false],
        [true, false],
        [false, true],
      ]);
    },
  );

  it.each([700, 1000, 1280])(
    "has Details next after the line with their button, before the terminal, %i wide",
    (width) => {
      const container = openBeside(width, { details: true });
      const order = [...container.querySelectorAll(".bz-shell-line, aside, textarea")];
      expect(order.map(({ tagName }) => tagName)).toEqual(["DIV", "ASIDE", "TEXTAREA"]);
    },
  );

  it("closes Details over the screen and goes to the terminal on one Escape", () => {
    resize(1000, 800);
    openShell("/agents/a1", TERMINALS);
    chord("KeyB", "B", { alt: true });
    const before = [anywhere("aside:Details").length, ...place()];
    pressKey("Escape");
    expect([before, anywhere("aside:Details"), place()]).toEqual([
      [1, "/agents/a1", false],
      [],
      ["/agents/a1", true],
    ]);
  });

  it("only closes medium's drawer on its Close button", async () => {
    resize(700, 800);
    openShell("/agents/a1", TERMINALS);
    chord("KeyB", "B");
    act(() => press(document.body, ".sheet button", "Close"));
    await act(async () => {});
    const closed = [sheets(), place()];
    pressKey("Escape", document.body);
    expect([closed, place()]).toEqual([
      [[], ["/agents/a1", false]],
      ["/agents/a1", true],
    ]);
  });

  it("only closes another sheet on its Escape", async () => {
    resize(700, 800);
    openShell("/agents/a1", TERMINALS);
    chord("Slash", "?");
    pressKey("Escape", document.querySelector(".sheet [role=dialog]"));
    await act(async () => {});
    const closed = [sheets(), place()];
    // The closed list gives focus back in a browser; in happy-dom its filter keeps it.
    act(() => document.querySelector<HTMLElement>(".bz-shell-top button")?.focus());
    pressKey("Escape");
    expect([closed, place()]).toEqual([
      [[], ["/agents/a1", false]],
      ["/agents/a1", true],
    ]);
  });

  it("picks a project by its key in the switcher's dialog, which closes with focus on its button", async () => {
    resize(1280, 800);
    const { container, fake } = openShell("/settings");
    listOneAgent(fake);
    listProjects(fake, [
      [1, "willow"],
      [2, "lark"],
    ]);
    const switcher = () => container.querySelector<HTMLElement>(".project-switcher button");
    act(() => switcher()?.click());
    const before = [dialogs(), said(switcher())];
    chord("Digit1", "!");
    await settle();
    expect([before, dialogs(), said(switcher()), document.activeElement === switcher()]).toEqual([
      [1, "Project: lark 1 agent "],
      0,
      "Project: willow 0 agents ",
      true,
    ]);
  });

  it("closes the project switcher's dialog as the window shrinks to another switcher", async () => {
    resize(1280, 800);
    const { container, fake } = openShell("/settings");
    listOneAgent(fake);
    act(() => container.querySelector<HTMLElement>(".project-switcher button")?.click());
    act(() => resize(390, 844));
    act(() => press(container, '[role="tab"]', "Fleet"));
    await settle();
    expect([dialogs(), container.querySelectorAll(".project-switcher").length]).toEqual([0, 1]);
  });

  it("only closes the project switcher's menu on its Escape, over a compact window's Fleet tab", async () => {
    resize(400, 800);
    const { container, fake } = openShell("/agents/a1", TERMINALS);
    act(() => press(container, '[role="tab"]', "Fleet"));
    listOneAgent(fake);
    act(() => container.querySelector<HTMLElement>(".project-switcher button")?.click());
    const before = dialogs();
    pressKey("Escape", document.querySelector("[role=dialog]"));
    await act(async () => {});
    const closed = [dialogs(), place()];
    pressKey("Escape", document.body);
    await act(async () => {});
    expect([before, closed, place()]).toEqual([
      1,
      [0, ["/agents/a1", false]],
      ["/agents/a1", true],
    ]);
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

/** Where focus is: the centre, a screen's scroll pane, a control by what it says, or the page. */
const focused = () => {
  const active = document.activeElement;
  if (active === null || active === document.body) return "page";
  if (active.tagName === "MAIN") return "centre";
  return active.getAttribute("role") === "region" ? "pane" : said(active);
};

/** Presses F6 where focus is, as the landmarks' own key. */
function f6() {
  const target = document.activeElement ?? document.body;
  act(() => {
    target.dispatchEvent(
      new KeyboardEvent("keydown", { key: "F6", bubbles: true, cancelable: true }),
    );
  });
}

/** Lets React Aria take its turn after focus leaves, and the shell its own after. */
const settle = () => act(() => new Promise((resolve) => setTimeout(resolve, 50)));

describe("the shell's focus", () => {
  it("puts focus on the centre when a move leaves it on the page", () => {
    resize(1280, 800);
    openShell("/tasks");
    const seen = [focused()];
    act(() => navigate({ name: "settings" }));
    seen.push(focused());
    expect(seen).toEqual(["page", "centre"]);
  });

  it("puts focus on the screen's scroll pane when a move leaves it on the page", () => {
    resize(1280, 800);
    openShell("/tasks", PANED);
    const seen = [focused()];
    act(() => navigate({ name: "settings" }));
    seen.push(focused());
    expect(seen).toEqual(["page", "pane"]);
  });

  it("puts focus on a whole-page message's first way on, not on the page around it", () => {
    resize(1280, 800);
    const { container } = openShell("/tasks", {
      ...PLAIN,
      settings: { centre: () => createElement(Message), details: named },
      tasks: { centre: () => createElement(Late), details: named },
    });
    const centre = container.querySelector("main");
    act(() => centre?.focus());
    const seen = [focused()];
    act(() => press(container, "main button", "Load"));
    seen.push(focused());
    act(() => navigate({ name: "settings" }));
    seen.push(focused());
    expect(seen).toEqual(["centre", "Go to Tasks", "Go to Tasks"]);
  });

  it("moves focus to the Fleet tab a message leads to, on a phone alone", () => {
    const [phone, computer] = [390, 1280].map((width) => {
      resize(width, 844);
      const way = createElement(PageMessage, { title: "Nothing." }, createElement(FleetWay));
      const { container } = openShell("/tasks", everywhere({ centre: () => way }));
      act(() => press(container, "main button", "Go to Fleet"));
      return [container.querySelector("main") === null, focused()];
    });
    expect([phone, computer]).toEqual([
      [true, "Fleet"],
      [false, "page"],
    ]);
  });

  it("puts focus on the new screen's scroll pane when it was on the centre around the one before", () => {
    resize(1280, 800);
    const { container } = openShell("/tasks", { ...PANED, tasks: { centre: named } });
    act(() => container.querySelector("main")?.focus());
    const seen = [focused()];
    act(() => navigate({ name: "settings" }));
    seen.push(focused());
    expect(seen).toEqual(["centre", "pane"]);
  });

  it("brings focus to the list of Needs you by its key there, and leaves it within the list", () => {
    resize(1280, 800);
    const button = createElement("button", { type: "button" }, "A card's");
    const { container } = openShell(
      "/needs-you",
      everywhere({ centre: () => createElement(ScrollPane, { label: "List" }, button) }),
    );
    const seen = [".bz-shell-rail", "main", "main button"].map((from) => {
      act(() => container.querySelector<HTMLElement>(from)?.focus());
      chord("KeyI", "I");
      return focused();
    });
    expect(seen).toEqual(["pane", "pane", "A card's"]);
  });

  it("brings focus to the list of Needs you by its key from what has it there unseen", () => {
    resize(1280, 800);
    const button = createElement("button", { type: "button" }, "A card's");
    const { container } = openShell(
      "/needs-you",
      everywhere({ centre: () => createElement(ScrollPane, { label: "List" }, button) }),
    );
    act(() => container.querySelector<HTMLElement>("main button")?.focus());
    for (const pane of container.querySelectorAll("main .bz-scroll-pane")) {
      vi.spyOn(pane, "querySelector").mockReturnValue(null);
    }
    chord("KeyI", "I");
    expect(focused()).toBe("pane");
  });

  it("brings focus to the list of Needs you by its key from a control the page before had too", () => {
    resize(1280, 800);
    const { container } = openShell("/tasks", PANED);
    act(() => container.querySelector<HTMLElement>(".bz-shell-top button")?.focus());
    chord("KeyI", "I");
    expect(focused()).toBe("pane");
  });

  it("leaves focus on a control a move keeps", () => {
    resize(1280, 800);
    const { container } = openShell("/tasks");
    act(() => container.querySelector<HTMLElement>(".bz-shell-top button")?.focus());
    act(() => navigate({ name: "settings" }));
    expect(focused()).toBe("Fleet");
  });

  it.each([
    ["the centre", SCREENS, "centre"],
    ["the screen's scroll pane", PANED, "pane"],
  ])(
    "puts focus on %s when the Details that held it are no longer drawn",
    async (_, screens, at) => {
      resize(1280, 800);
      const { container } = openShell("/tasks", screens);
      act(() => container.querySelector<HTMLElement>(".bz-shell-details")?.focus());
      const before = document.activeElement?.getAttribute("aria-label");
      act(() => resize(1000, 800));
      await vi.waitFor(() => expect([before, focused()]).toEqual(["Details", at]));
    },
  );

  it("lands on the centre, not on what scrolls in the Details beside it", () => {
    resize(1280, 800);
    openShell("/tasks", everywhere({ centre: named, details: inPane }));
    act(() => navigate({ name: "settings" }));
    expect(focused()).toBe("centre");
  });

  it("puts focus on the centre when F6 comes to it on a screen with no scroll pane", () => {
    resize(1280, 800);
    const { container } = openShell("/tasks");
    act(() => container.querySelector<HTMLElement>(".bz-shell-rail")?.focus());
    f6();
    expect(focused()).toBe("centre");
  });

  it("puts focus on the screen's scroll pane when F6 comes to the centre", () => {
    resize(1280, 800);
    const { container } = openShell("/tasks", PANED);
    act(() => container.querySelector<HTMLElement>(".bz-shell-rail")?.focus());
    f6();
    expect(focused()).toBe("pane");
  });
});

describe("the shell's word of the daemon", () => {
  it("says at the head of the centre when it can't reach the daemon", () => {
    const { container, fake } = openShell("/tasks");
    act(() => fake.down());
    expect(container.querySelector("main > [role=status]")?.textContent).toBe(
      "Can't reach Bazhen. Showing what it last said.",
    );
  });

  it("leaves focus that a toast's control gave up to the page's bare ground there", async () => {
    // The page's element for its overlays, where the toasts' region mounts, as index.html has it.
    document.body.appendChild(document.createElement("div")).id = "overlays";
    const { fake } = openShell("/tasks");
    act(() => fake.anotherBuild(true));
    const reload = [...document.querySelectorAll<HTMLElement>("#overlays .toast button")].find(
      (button) => said(button) === "Reload",
    );
    act(() => reload?.focus());
    const seen = [focused()];
    act(() => reload?.blur());
    await settle();
    seen.push(focused());
    expect(seen).toEqual(["Reload", "page"]);
  });
});
