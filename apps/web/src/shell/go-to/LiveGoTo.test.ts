// @vitest-environment happy-dom
import { act, createElement } from "react";
import { type Root, createRoot } from "react-dom/client";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { AgentListRow, ShellListRow } from "@bazhen/protocol/web";
import { fakeHost } from "../../host/host.fixture.ts";
import { HostContext } from "../../host/hooks.ts";
import { answerOf, namedFile, namedFolder, namedTask } from "../../subjects/search.fixture.ts";
import { fakeSubjects, wireId } from "../../subjects/subjects.fixture.ts";
import { ProjectsProvider, useProjects } from "../project.tsx";
import { projectsBody, rowsBody } from "../projects.fixture.ts";
import { navigate } from "../router.tsx";
import { LiveGoTo } from "./LiveGoTo.tsx";
import { SeekContext } from "./seek.ts";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const roots: Root[] = [];

afterEach(() => {
  for (const root of roots.splice(0)) act(() => root.unmount());
  document.body.replaceChildren();
  window.history.replaceState(null, "", "/");
  vi.useRealTimers();
});

const nothing = () => undefined;

/** The name of what the rail shows, as it would head its list. */
function Current() {
  return createElement("h2", null, useProjects().shown?.name);
}

/** Go to over fake stores, closed until `open` says otherwise. */
function goTo(opensAgent = true, answer?: (path: string) => unknown) {
  const fake = fakeSubjects(answer);
  const sought: string[] = [];
  const seek = (find: string) => void sought.push(find);
  const { host } = fakeHost();
  const root = createRoot(document.body.appendChild(document.createElement("div")));
  roots.push(root);
  const draw = (isOpen: boolean) => {
    const props = { isOpen, opensAgent, onOpenChange: nothing, close: nothing };
    const page = createElement(
      ProjectsProvider,
      null,
      createElement(Current),
      createElement(LiveGoTo, props),
    );
    const seeking = createElement(SeekContext, { value: seek }, page);
    const provided = createElement(fake.Provide, null, seeking);
    act(() => root.render(createElement(HostContext, { value: host }, provided)));
  };
  draw(false);
  return { fake, sought, open: () => draw(true), close: () => draw(false) };
}

/** The subscription Go to opened for `view`. */
const subOf = (fake: ReturnType<typeof goTo>["fake"], view: string) => {
  const open = fake.sent.find((s) => s.type === "open" && s.view === view);
  return open?.type === "open" ? open.sub : 0;
};

/** Types `text` into Go to's field, as a person does. */
function type(text: string) {
  const field = document.querySelector<HTMLInputElement>(".command-palette-input");
  act(() => {
    Reflect.set(HTMLInputElement.prototype, "value", text, field);
    field?.dispatchEvent(new Event("input", { bubbles: true }));
  });
}

const answered = () => act(() => vi.advanceTimersByTimeAsync(100));
const enter = () =>
  act(() => {
    const key = { key: "Enter", bubbles: true, cancelable: true };
    document
      .querySelector(".command-palette-input")
      ?.dispatchEvent(new KeyboardEvent("keydown", key));
  });

const current = () => document.querySelector("h2")?.textContent;

/** Two projects, lark first, seen from the page of lark's agent. */
function twoProjects(opensAgent = true) {
  act(() => navigate({ name: "agent", id: wireId("agent", 1) }));
  const page = goTo(opensAgent);
  act(() =>
    page.fake.view(
      subOf(page.fake, "agents"),
      projectsBody([
        ["lark", [1]],
        ["fern", [2, 3]],
      ]),
    ),
  );
  const made = rowsBody([
    [1, "lark"],
    [2, "fern"],
  ]);
  act(() => page.fake.view(subOf(page.fake, "work.projects"), made));
  page.open();
  return page;
}

const rows = () => [...document.querySelectorAll<HTMLElement>("[role=menuitem]")];
/** A part of a row as it is drawn, where it is read out in other words. */
const drawn = (row: HTMLElement, part: string) => {
  const all = row.querySelector(`.command-palette-${part}`);
  return (all?.querySelector("[aria-hidden]") ?? all)?.textContent;
};
const labels = () => rows().map((row) => drawn(row, "label"));
const listed = () => rows().map((row) => [drawn(row, "label"), drawn(row, "detail")]);
const pick = (label: string) =>
  act(() =>
    rows()
      .find((row) => drawn(row, "label") === label)
      ?.click(),
  );

/** The shells view's `n`th row, a standalone shell unless `over` says otherwise. */
const shell = (n: number, over: Partial<ShellListRow>): ShellListRow => ({
  id: wireId("term", n),
  environmentId: wireId("env", 1),
  state: "running",
  generation: 1,
  linkedAgentId: null,
  name: null,
  label: "larkspur",
  busy: false,
  cwd: "/srv/larkspur",
  currentCwd: null,
  needsRestart: false,
  openedAt: null,
  creatingSince: null,
  started: true,
  givenUp: false,
  retypeable: false,
  ...over,
});

/** The agents view's `n`th row. */
const agent = (n: number, over: Partial<AgentListRow> = {}): AgentListRow => ({
  id: wireId("agent", n),
  label: `@lark-${n}`,
  name: `lark-${n}`,
  project: "lark",
  harness: "claude-code",
  state: "running",
  activity: "working",
  background: null,
  needsYou: false,
  pinned: false,
  shells: { total: 0, busy: 0 },
  startOverdueAt: null,
  startPhase: null,
  remote: false,
  headline: null,
  stateChangedAt: "2026-12-20T10:00:00.000Z",
  contextUsedPercent: null,
  model: null,
  labels: {},
  ...over,
});

const AGENTS = {
  fields: { liveCount: 2 },
  lists: {
    groups: [],
    agents: [
      agent(2, { headline: { text: "Waiting on CI", at: "2026-12-20T10:00:00.000Z" } }),
      agent(1),
    ],
  },
};

const SHELLS = {
  fields: { shellCount: 2 },
  lists: {
    folders: [],
    shells: [
      shell(1, { label: "notes", cwd: "/srv/notes" }),
      shell(2, { label: "tests", linkedAgentId: wireId("agent", 1) }),
    ],
  },
};

/** What every row of the tasks view has, of the `n`th task. */
const task = (n: number, title: string) => ({
  id: wireId("task", n),
  shortId: `LK-${n}`,
  title,
  project: "lark",
  links: [],
  linkCount: 0,
});

const FREE = { createdBy: null, createdAt: "2026-12-20T10:00:00.000Z", waitsOn: [] };

const TASKS = {
  fields: { heldCount: 1, availableCount: 1, putOffCount: 1, finishedCount: 1 },
  lists: {
    held: [
      {
        ...task(1, "Sync"),
        holders: [],
        holderCount: 0,
        heldSince: "2026-12-20T10:00:00.000Z",
        parentShortId: null,
      },
    ],
    available: [{ ...task(2, "Merge"), ...FREE, waitsOnCount: 0 }],
    putOff: [{ ...task(3, "Ship"), ...FREE, waitsOnCount: 0 }],
    finished: [{ ...task(4, "Trim"), outcome: "done", finishedAt: "2026-12-20T10:00:00.000Z" }],
  },
};

describe("LiveGoTo", () => {
  it("adds no read to the rail's until it is first opened, and none at a later opening", () => {
    const { fake, open, close } = goTo();
    const before = [...fake.sent];
    open();
    close();
    open();
    expect([before, fake.sent.slice(before.length)]).toEqual([
      [
        expect.objectContaining({ view: "agents", args: { live: 200 } }),
        { type: "get", path: "/v1/presets" },
        expect.objectContaining({ view: "work.projects" }),
      ],
      [
        expect.objectContaining({ view: "work.tasks" }),
        expect.objectContaining({ view: "shells", args: { shown: 100 } }),
      ],
    ]);
  });

  it("lists the shells the daemon shows, and follows a change", () => {
    const { fake, open } = goTo();
    open();
    act(() => fake.view(subOf(fake, "shells"), SHELLS));
    type("$");
    const first = listed();
    const renamed = shell(1, { label: "journal", cwd: "/srv/notes" });
    act(() => fake.changes(subOf(fake, "shells"), [{ op: "put", list: "shells", row: renamed }]));
    expect([first, listed()[0]]).toEqual([
      [
        ["notes", "/srv/notes"],
        ["tests", "with an agent"],
      ],
      ["journal", "/srv/notes"],
    ]);
  });

  it("lists the live agents in the view's order, and goes to the one picked", () => {
    const { fake, open } = goTo();
    open();
    act(() => fake.view(subOf(fake, "agents"), AGENTS));
    act(() => fake.view(subOf(fake, "shells"), SHELLS));
    type("@");
    const agents = listed();
    pick("@lark-2");
    const path = window.location.pathname;
    expect([agents, path]).toEqual([
      [
        ["@lark-2", "lark · Waiting on CI"],
        ["@lark-1", "lark"],
      ],
      `/agents/${wireId("agent", 2)}`,
    ]);
  });

  it("says an agent's project as it is written, and none once it was forgotten", () => {
    const { fake, open } = goTo();
    open();
    const agents = [agent(1), agent(2, { project: "birch" })];
    act(() => fake.view(subOf(fake, "agents"), { ...AGENTS, lists: { ...AGENTS.lists, agents } }));
    act(() => fake.view(subOf(fake, "work.projects"), rowsBody([[1, "Lark"]])));
    type("@");
    expect(listed()).toEqual([
      ["@lark-1", "Lark"],
      ["@lark-2", undefined],
    ]);
  });

  it("lists the tasks the daemon does, those held first, and goes to the one picked", () => {
    const { fake, open } = goTo();
    open();
    act(() => fake.view(subOf(fake, "work.tasks"), TASKS));
    type("#");
    const tasks = listed();
    pick("LK-3");
    expect([tasks, window.location.pathname]).toEqual([
      [
        ["LK-1", "Sync"],
        ["LK-2", "Merge"],
        ["LK-3", "Ship"],
        ["LK-4", "Trim"],
      ],
      "/tasks/LK-3",
    ]);
  });

  it("finds the task whose page's address is pasted", () => {
    const { fake, open } = goTo();
    open();
    act(() => fake.view(subOf(fake, "work.tasks"), TASKS));
    type(`${window.location.origin}/tasks/LK-3`);
    expect(listed()).toEqual([["LK-3", "Ship"]]);
  });

  it("names the agent a shell was opened for", () => {
    const { fake, open } = goTo();
    open();
    act(() => fake.view(subOf(fake, "agents"), AGENTS));
    act(() => fake.view(subOf(fake, "shells"), SHELLS));
    type("$");
    expect(listed()[1]).toEqual(["tests", "with @lark-1"]);
  });

  it("drops an agent that leaves the daemon's list, and a shell that closes", () => {
    const { fake, open } = goTo();
    open();
    act(() => fake.view(subOf(fake, "agents"), AGENTS));
    act(() => fake.view(subOf(fake, "shells"), SHELLS));
    type("r");
    const before = labels();
    act(() =>
      fake.changes(subOf(fake, "agents"), [{ op: "drop", list: "agents", id: wireId("agent", 2) }]),
    );
    act(() =>
      fake.changes(subOf(fake, "shells"), [{ op: "drop", list: "shells", id: wireId("term", 1) }]),
    );
    expect([before, labels()]).toEqual([
      ["@lark-2", "@lark-1", "notes", "tests"],
      ["@lark-1", "tests"],
    ]);
  });

  it("lists the rail's projects in their scope", () => {
    twoProjects();
    type("!");
    expect(listed()).toEqual([
      ["All projects", "3 agents · active now"],
      ["lark", "1 agent · active now"],
      ["fern", "2 agents · active now"],
      ["No project", "No agents"],
    ]);
  });

  it("makes the picked project current and opens its first agent", () => {
    twoProjects();
    type("!");
    pick("fern");
    expect([current(), window.location.pathname]).toEqual([
      "fern",
      `/agents/${wireId("agent", 2)}`,
    ]);
  });

  it("shows all projects once they are picked, and keeps the page", () => {
    twoProjects();
    type("!");
    pick("All projects");
    expect([current(), window.location.pathname]).toEqual([
      "All projects",
      `/agents/${wireId("agent", 1)}`,
    ]);
  });

  it("switches project and keeps the page where a pick opens no agent", () => {
    twoProjects(false);
    type("!");
    pick("fern");
    expect([current(), window.location.pathname]).toEqual([
      "fern",
      `/agents/${wireId("agent", 1)}`,
    ]);
  });

  it.each([
    ["a standalone shell to its own page", "notes", `/shells/${wireId("term", 1)}`],
    ["an agent's shell to that agent", "tests", `/agents/${wireId("agent", 1)}`],
  ])("goes from %s", (_, label, path) => {
    const { fake, open } = goTo();
    open();
    act(() => fake.view(subOf(fake, "shells"), SHELLS));
    type("$");
    pick(label);
    expect(window.location.pathname).toBe(path);
  });

  describe("over what the notebook has by its name", () => {
    const NAMES = [
      namedTask(3, "Ship the mail"),
      namedFolder("mail", "plans"),
      namedFile("mail.html", [9, "Draw"]),
    ];

    /** Open, with the open tasks known, over a daemon that has `NAMES` for whatever is typed. */
    function named() {
      vi.useFakeTimers();
      const page = goTo(true, (path) =>
        path.startsWith("/v1/search") ? answerOf([], { names: NAMES }) : undefined,
      );
      page.open();
      act(() => page.fake.view(subOf(page.fake, "work.tasks"), TASKS));
      return page;
    }
    it("lists them once they are there, and goes to the folder picked", async () => {
      named();
      type("mail");
      const before = document.querySelector(".command-palette-empty")?.textContent;
      await answered();
      const after = labels();
      pick("mail");
      expect([before, after, window.location.pathname]).toEqual([
        "Searching…",
        ["LK-3", "mail", "mail.html", "All results for “mail”"],
        "/notebook/projects/larkspur/plans/mail/",
      ]);
    });

    it("goes to the first of them where Enter follows the word at once", async () => {
      named();
      type("mail");
      enter();
      const before = window.location.pathname;
      await answered();
      expect([before, window.location.pathname]).toEqual(["/", "/tasks/LK-3"]);
    });

    it("goes at once to an open task found by the word, which stays first as they come", async () => {
      named();
      type("ship");
      enter();
      const at = window.location.pathname;
      await answered();
      expect([at, labels()[0], window.location.pathname]).toEqual([
        "/tasks/LK-3",
        "LK-3",
        "/tasks/LK-3",
      ]);
    });

    it("leads on to all that the Notebook finds, with the words typed", async () => {
      const { sought } = named();
      type(" the mail ");
      await answered();
      pick("All results for “the mail”");
      expect([sought, window.location.pathname]).toEqual([["the mail"], "/notebook"]);
    });
  });
});
