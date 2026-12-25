// @vitest-environment happy-dom
import type { HarnessId, StartPhase } from "@bazhen/protocol/web";
import { act, createElement, Fragment, useState } from "react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { listedLauncher, wireCard, wireId } from "../agent/agent.fixture.ts";
import { mounted } from "../needs-you/needs.fixture.ts";
import { type Project, ProjectsProvider, useProjects } from "../../shell/project.tsx";
import { type Groups, projectsBody } from "../../shell/projects.fixture.ts";
import { keepLastRoom } from "../../terminal/last-room.ts";
import { StreamsContext } from "../../terminal/streams.ts";
import { roleDefinition, rolesAnswer } from "../../subjects/roles.fixture.ts";
import { fakeStreams } from "../../terminal/terminal.fixture.ts";
import { StartAgent } from "./StartAgent.tsx";

const { mount, unmount } = mounted();
afterEach(() => {
  unmount();
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
  vi.useRealTimers();
});

const ID = wireId("agent", 4);
const STARTED = { agentId: ID, terminalId: null, eventIds: [] };

const refused = (code: string | null, message: string) =>
  Promise.reject(Object.assign(new Error(message), { problem: { code, message } }));

/** The dialog, open, and two buttons that open it again: on no project, and on the current one. */
function Opened() {
  const [isOpen, setOpen] = useState(true);
  const { current } = useProjects();
  const [project, setProject] = useState<Project | undefined>();
  const opener = (label: string, on: Project | undefined) => {
    const onClick = () => {
      setProject(on);
      setOpen(true);
    };
    return createElement("button", { type: "button", onClick }, label);
  };
  const dialog = createElement(StartAgent, {
    isOpen,
    project,
    onOpenChange: setOpen,
    onStarted: (go) => {
      setOpen(false);
      go();
    },
  });
  return createElement(
    Fragment,
    null,
    opener("Again", undefined),
    opener("Beside", current),
    dialog,
  );
}
const Page = () => createElement(ProjectsProvider, null, createElement(Opened));

const noAnswer = () => refused("unavailable", "");

const roleOf = (key: string, title: string, needs: string[] = []) =>
  roleDefinition(key, { title, needs });
const ROLES = rolesAnswer([roleOf("lead", "Lead", ["project"]), roleOf("worker", "Worker")]);

const LAUNCH = /^\/v1\/(?:roles\/[^/]+\/)?agents$/;

/**
 * Draws the page; each launch is answered by `reply`, the roles by `roles`, the launchers by
 * `launchers`, and all else by `others`, given its path.
 */
function open(
  reply: () => unknown,
  others: (path: string) => unknown = noAnswer,
  roles: () => unknown = () => ROLES,
  launchers: () => unknown = () => ({ launchers: [], problem: null }),
) {
  window.history.replaceState(null, "", "/needs-you");
  const answer = (path: string) => {
    if (LAUNCH.test(path)) return reply();
    if (path === "/v1/launchers") return launchers();
    return path === "/v1/roles" ? roles() : others(path);
  };
  const page = mount(answer, null);
  const streams = fakeStreams({ screen: "" });
  page.render(createElement(StreamsContext, { value: streams }, createElement(Page)));
  const launches = () =>
    page.fake.sent.flatMap((s) => (s.type === "act" && LAUNCH.test(s.path) ? [s] : []));
  return { launches, fake: page.fake, streams };
}

/** The path of a view it read once. */
const viewRead = (s: ReturnType<typeof open>["fake"]["sent"][number]) =>
  s.type === "get" && !["/v1/roles", "/v1/launchers"].includes(s.path) ? [s.path] : [];

const field = (label: string) =>
  [...document.querySelectorAll("label")]
    .find((l) => l.textContent?.startsWith(label))
    ?.querySelector("input");

/** Types `text` in the field `label` names, as React hears it. */
const type = (label: string, text: string) =>
  act(() => {
    const input = field(label);
    // Past React's own setter on the element, which would hide the change from it.
    Reflect.set(HTMLInputElement.prototype, "value", text, input);
    input?.dispatchEvent(new Event("input", { bubbles: true }));
  });

const button = (label: string) =>
  [...document.querySelectorAll<HTMLButtonElement>("button")].find((b) =>
    b.textContent?.startsWith(label),
  );

/** Presses `label`'s button and lets what it asked settle. */
const press = (label: string) =>
  act(async () => {
    button(label)?.click();
    await new Promise((resolve) => setTimeout(resolve, 0));
  });

const alerts = () =>
  [...document.querySelectorAll('.start-agent [role="alert"]')].map((e) => e.textContent);
/** Whether the field `label` names is marked wrong, and the words that describe it. */
const wrong = (label: string) => {
  const input = field(label);
  const by = input?.getAttribute("aria-describedby");
  return [
    input?.getAttribute("aria-invalid"),
    by == null ? null : document.getElementById(by)?.textContent,
  ];
};
const dialogs = () => document.querySelectorAll("[role=dialog]").length;

/** Answers the fleet's view with the live agents of `groups`. */
function fleet(fake: ReturnType<typeof open>["fake"], groups: Groups) {
  const asked = fake.sent.filter((s) => s.type === "open").filter((s) => s.view === "agents");
  for (const { sub } of asked) act(() => fake.view(sub, projectsBody(groups)));
}

const MADE = {
  projectId: wireId("proj", 9),
  name: "Lark",
  folder: "/home/ana/lark",
  eventIds: [1],
};
/** Answers a project's save with `made`, or what it makes, and nothing else. */
const saving = (made: unknown) => (path: string) => {
  if (path !== "/v1/projects") return noAnswer();
  return typeof made === "function" ? made() : made;
};
/** The projects it asked to save. */
const saves = (fake: ReturnType<typeof open>["fake"]) =>
  fake.sent.flatMap((s) => (s.type === "act" && s.path === "/v1/projects" ? [s] : []));
/** Chooses New project, and names it and its folder. */
async function fillNew(name: string, folder: string) {
  await choose("New project");
  type("Project name", name);
  type("Directory", folder);
}
/** Refuses the folder of a start to come, and answers nothing else. */
const wrongFolder = (path: string) =>
  path.endsWith("/default-name") ? refused("invalid_request", "/lark does not exist") : noAnswer();
const leave = (label: string) =>
  act(() => field(label)?.dispatchEvent(new FocusEvent("focusout", { bubbles: true })));

/** Answers the view of the saved projects with `names`, each in a folder of its name. */
function saved(fake: ReturnType<typeof open>["fake"], ...names: string[]) {
  const projects = names.map((name, i) => ({
    id: wireId("proj", i),
    name,
    folder: `/saved/${name}`,
    createdAt: "2026-12-20T10:00:00.000Z",
    groupId: `grp_${name}`,
  }));
  const asked = fake.sent
    .filter((s) => s.type === "open")
    .filter((s) => s.view === "work.projects");
  for (const { sub } of asked) act(() => fake.view(sub, { fields: {}, lists: { projects } }));
}

/**
 * Answers the fleet's view with one agent of `harness` starting in lark, its start in `startPhase`,
 * and the live agents of `others`.
 */
function oneStarts(
  fake: ReturnType<typeof open>["fake"],
  startPhase: StartPhase | null,
  others: Groups = [],
  harness: HarnessId = "codex",
) {
  const { fields, lists } = projectsBody([["lark", [1]], ...others]);
  const starting = { harness, state: "starting", startPhase };
  const agents = (lists["agents"] ?? []).map((row, i) => (i === 0 ? { ...row, ...starting } : row));
  const asked = fake.sent.filter((s) => s.type === "open").filter((s) => s.view === "agents");
  for (const { sub } of asked) act(() => fake.view(sub, { fields, lists: { ...lists, agents } }));
}

const never = () => new Promise(() => undefined);

/** The paths of the reads it has stopped. */
const stopped = ({ sent, reads }: ReturnType<typeof open>["fake"]) =>
  sent
    .flatMap((s) => (s.type === "get" ? [s.path] : []))
    .filter((_, i) => reads[i]?.signal?.aborted);

const cardPath = (n: number) => `/v1/views/agent?id=${encodeURIComponent(wireId("agent", n))}`;

/** What the dialog says of the roles while it reads them. */
const rolesWait = () =>
  document.querySelector('.start-agent-roles ~ .start-agent-hint[role="status"]')?.textContent;

/** What the dialog says its start waits on. */
const waitsOn = () => document.querySelector('.start-agent-wait[role="status"]')?.textContent;

/** What the agent whose view is at `path` says of its project, each agent in a folder of its own. */
const cardAt = (project: string) => (path: string) => card(project, `/src/${path.slice(-1)}`);

const card = (project: string, cwd = "/src/lark", lastStartedAt?: string) => ({
  at: 1,
  body: {
    fields: {},
    lists: {
      agent: [
        wireCard({
          project,
          cwd,
          launchedBy: null,
          launchedByLabel: null,
          ...(lastStartedAt === undefined ? {} : { lastStartedAt }),
        }),
      ],
    },
  },
});

/** The agent whose view is at `path`, started by agent 1 of lark in a worktree. */
const worker = (path: string) =>
  wireCard({
    project: "lark",
    cwd: `/wt/${path.slice(-1)}`,
    launchedBy: wireId("agent", 1),
    lastStartedAt: "2026-07-03T00:00:00.000Z",
  });

/**
 * Answers for lark's agents: those of `people`, by number, a person started, and agent 1 has since
 * started the others, each in a worktree of its own.
 */
const larkOf = (people: Readonly<Record<number, ReturnType<typeof card>>>) => {
  const started = new Map(Object.entries(people).map(([n, said]) => [cardPath(Number(n)), said]));
  return (path: string) =>
    started.get(path) ?? { at: 1, body: { fields: {}, lists: { agent: [worker(path)] } } };
};

const projectRows = () => [
  ...document.querySelectorAll<HTMLButtonElement>(".start-agent-projects li > button"),
];

/** Chooses the project whose row starts with `name`. */
async function choose(name: string) {
  await press("Project: ");
  await act(async () => {
    projectRows()
      .find((row) => row.textContent.startsWith(name))
      ?.click();
    await new Promise((resolve) => setTimeout(resolve, 0));
  });
}

const roles = () => [...document.querySelectorAll<HTMLInputElement>(".start-agent-role input")];
const role = () => roles().find((input) => input.checked)?.value;
/** The words of each role that is off for want of a project. */
const needing = () =>
  [...document.querySelectorAll(".start-agent-role:has(.start-agent-role-needs)")].map((row) =>
    row.textContent?.replace(/\s+/g, " "),
  );
/** What the group of roles is described by. */
const rolesNote = () => {
  const id = document.querySelector(".start-agent-roles")?.getAttribute("aria-describedby");
  return document.getElementById(id ?? "")?.textContent;
};
const pickRole = (key: string) =>
  act(() =>
    roles()
      .find((input) => input.value === key)
      ?.click(),
  );

/** Lays the role list out, `height` tall over rows of 50px; `resize` changes that and says so. */
function layRoles(height: number) {
  const size = { height };
  const watched = new Map<Element, () => void>();
  vi.stubGlobal(
    "ResizeObserver",
    class {
      readonly #seen: () => void;
      readonly #mine = new Set<Element>();
      constructor(seen: () => void) {
        this.#seen = seen;
      }
      observe(element: Element) {
        if (!element.matches(".start-agent-role-list")) return;
        this.#mine.add(element);
        watched.set(element, this.#seen);
        this.#seen();
      }
      disconnect() {
        for (const element of this.#mine) watched.delete(element);
      }
    },
  );
  vi.spyOn(Element.prototype, "getBoundingClientRect").mockImplementation(function (this: Element) {
    if (this.matches(".start-agent-role-list")) return new DOMRect(0, 0, 500, size.height);
    const row = [...document.querySelectorAll(".start-agent-role")].indexOf(this);
    return new DOMRect(0, row * 50 - (this.parentElement?.scrollTop ?? 0), 500, 50);
  });
  return {
    resize: (to: number) => {
      size.height = to;
      for (const seen of watched.values()) seen();
    },
    scrolled: () => document.querySelector(".start-agent-role-list")?.scrollTop,
  };
}

/** Answers the view of the folders used last with `folders`, the latest first. */
function used(fake: ReturnType<typeof open>["fake"], ...folders: string[]) {
  const rows = folders.map((folder, i) => ({
    id: `dir_${i}`,
    folder,
    usedAt: "2026-12-20T10:00:00Z",
  }));
  const fields = { folderCount: rows.length, tooLongCount: 0 };
  const asked = fake.sent
    .filter((s) => s.type === "open")
    .filter((s) => s.view === "recent_folders");
  for (const { sub } of asked) act(() => fake.view(sub, { fields, lists: { folders: rows } }));
}

/** How many subscriptions to the folders used last are open. */
function following(fake: ReturnType<typeof open>["fake"]) {
  const closed = fake.sent.flatMap((s) => (s.type === "close" ? [s.sub] : []));
  return fake.sent
    .flatMap((s) => (s.type === "open" && s.view === "recent_folders" ? [s.sub] : []))
    .filter((sub) => !closed.includes(sub)).length;
}

const recent = () =>
  [...document.querySelectorAll('[role="group"] button')].map((b) => b.textContent);

/** Lets what the form asked as it opened land. */
const settled = () => act(async () => new Promise((resolve) => setTimeout(resolve, 0)));

/** Draws the page with `launchers` named in the file. */
const openWith = (launchers: readonly object[], reply: () => unknown = () => STARTED) =>
  open(reply, pastOf, undefined, () => ({ launchers, problem: null }));

/** What is said under Harness, a line each. */
const launcherWords = () => {
  const group = document.querySelector('[aria-label="Harness"]');
  const by = document.getElementById(group?.getAttribute("aria-describedby") ?? "");
  return [...(by?.querySelectorAll("p") ?? [])].map((line) => line.textContent);
};

/** Each choice of harness, and whether it can be picked. */
const harnessChoices = () =>
  [...document.querySelectorAll('[aria-label="Harness"] label')].map((label) => [
    label.textContent,
    label.querySelector("input")?.disabled === false,
  ]);

const summary = () => document.querySelector(".start-agent-summary")?.textContent;

/** What is said by Start besides the summary. */
const notice = () => document.querySelector(".start-agent-wait")?.textContent;

/** The permissions More offers; none while it is folded. */
const modeLabels = () => [
  ...document.querySelectorAll<HTMLElement>('[aria-label="Permissions"] label'),
];
const modes = () => modeLabels().map((label) => label.textContent);
const pickMode = (name: string) =>
  act(() =>
    modeLabels()
      .find((label) => label.textContent === name)
      ?.click(),
  );
/** Lets what was typed settle, and what it asks for come. */
const settle = () => act(() => vi.advanceTimersByTimeAsync(300));
/** Picks `name` for the conversation, as More offers it. */
const pickConversation = (name: string) =>
  act(() =>
    [...document.querySelectorAll<HTMLElement>('[aria-label="Conversation"] label')]
      .find((label) => label.textContent === name)
      ?.click(),
  );
const MODELS = [{ id: "opus", name: "Opus", description: null }];
const PAST = {
  id: "0190a000-0000-7000-8000-000000000001",
  title: "Fix the parser",
  updatedAt: "2026-12-20T10:00:00.000Z",
  heldBy: null,
};
/** What is said under the choice of conversation. */
const conversationWords = () =>
  document.querySelector('[aria-label="Conversation"] + p')?.textContent;
/** Answers a read of the past conversations, and any other with `other`. */
const besidePast = (other: Promise<unknown>) => (path: string) =>
  path.includes("/sessions?") ? { sessions: [PAST] } : other;
/** Answers each read of the past conversations with the next of `lists`, and nothing else. */
const listing =
  (...lists: (typeof PAST)[][]) =>
  (path: string) =>
    path.includes("/sessions?") ? { sessions: lists.shift() } : noAnswer();
const pastOf = () => ({ sessions: [PAST], models: MODELS });
/** How many times a harness's models were read. */
const modelReads = (fake: ReturnType<typeof open>["fake"]) =>
  fake.sent.filter((s) => s.type === "get" && s.path.endsWith("/models")).length;
/** Answers each read of the models with the next of `lists`, and nothing else. */
const failingFirst = (lists: unknown[]) => (path: string) =>
  path.endsWith("/models") ? lists.shift() : noAnswer();
const pickModel = (id: string) =>
  act(() => {
    const select = document.querySelector("select");
    if (select === null) throw new Error("no model is offered");
    select.value = id;
    select.dispatchEvent(new Event("change", { bubbles: true }));
  });
const pickHarness = (id: string) =>
  act(() =>
    document.querySelector<HTMLInputElement>(`input[type="radio"][value="${id}"]`)?.click(),
  );

describe("StartAgent", () => {
  it("can't start until there is a directory", () => {
    open(() => STARTED);
    const before = button("Start")?.disabled;
    type("Directory", "~/src/lark");
    expect([before, button("Start")?.disabled]).toEqual([true, false]);
  });

  it("starts what was chosen, with no name when none was typed", async () => {
    const { launches } = open(() => STARTED);
    type("Directory", " ~/src/lark ");
    pickHarness("codex");
    await press("Start");
    expect(launches().map((l) => l.body)).toEqual([
      { harness: "codex", cwd: "~/src/lark", project: { none: true }, instructions: "none" },
    ]);
  });

  it("closes once started, says so, and opens the new agent's page", async () => {
    open(() => STARTED);
    type("Directory", "~/src/lark");
    type("Name", "wren");
    await press("Start");
    expect([
      dialogs(),
      document.querySelector(".toast")?.textContent,
      window.location.pathname,
    ]).toEqual([0, expect.stringContaining("Started wren."), `/agents/${ID}`]);
  });

  it("says the name the daemon gave an agent started with none", async () => {
    const body = { fields: {}, lists: { agent: [wireCard({ id: ID, name: "lark-4" })] } };
    const { fake } = open(
      () => STARTED,
      () => ({ at: 1, body }),
    );
    type("Directory", "~/src/lark");
    await press("Start");
    expect([fake.sent.flatMap(viewRead), document.querySelector(".toast")?.textContent]).toEqual([
      [`/v1/views/agent?id=${ID}`],
      expect.stringContaining("Started lark-4."),
    ]);
  });

  it("says why a start was refused, and keeps what was typed", async () => {
    open(() => refused("invalid_request", "~/src/lrk does not exist"));
    type("Directory", "~/src/lrk");
    type("Name", "wren");
    await press("Start");
    expect([alerts(), field("Directory")?.value, field("Name")?.value]).toEqual([
      ["~/src/lrk does not exist"],
      "~/src/lrk",
      "wren",
    ]);
  });

  it("gives an unanswered start the same key when tried again unchanged", async () => {
    const { launches } = open(() => refused(null, "couldn't reach the daemon"));
    type("Directory", "~/src/lark");
    await press("Start");
    await press("Start");
    const [first, second] = launches();
    expect([launches().length, second?.key]).toEqual([2, first?.key]);
  });

  it("gives a start changed since, or one refused, a key of its own", async () => {
    const answers = [
      refused(null, "couldn't reach the daemon"),
      refused("launch_failed", "claude isn't installed"),
      refused("launch_failed", "claude isn't installed"),
    ];
    for (const answer of answers) answer.catch(() => undefined);
    const { launches } = open(() => answers.shift());
    type("Directory", "~/src/lark");
    await press("Start");
    type("Directory", "~/src/wren");
    await press("Start");
    await press("Start");
    expect(new Set(launches().map((l) => l.key)).size).toBe(3);
  });

  it("asks nothing for a name no agent can have, and says why", async () => {
    const { launches } = open(() => STARTED);
    type("Directory", "~/src/lark");
    type("Name", "two words");
    await press("Start");
    expect([launches().length, alerts()]).toEqual([0, [expect.stringContaining("a name is")]]);
  });

  it("says a pending start waits on its harness's install, for as long as it runs", async () => {
    const { fake } = open(() => new Promise(() => undefined));
    oneStarts(fake, "installing");
    type("Directory", "~/src/lark");
    await act(async () =>
      document.querySelector<HTMLInputElement>('input[type="radio"][value="codex"]')?.click(),
    );
    const before = waitsOn();
    await press("Start");
    const during = waitsOn();
    oneStarts(fake, null);
    expect([before, during, waitsOn()]).toEqual([
      "",
      "Codex is installing first. That happens once, and can take a few minutes.",
      "",
    ]);
  });

  it("says a start in one project waits on its harness's install for another's agent", async () => {
    const { fake } = open(() => new Promise(() => undefined), cardAt("fern"));
    oneStarts(fake, "installing", [["fern", [2]]]);
    await choose("fern");
    await act(async () =>
      document.querySelector<HTMLInputElement>('input[type="radio"][value="codex"]')?.click(),
    );
    await press("Start");
    expect(waitsOn()).toContain("Codex is installing first.");
  });

  it("says nothing of an install by another harness than the one it starts", async () => {
    const { fake } = open(() => new Promise(() => undefined));
    oneStarts(fake, "installing");
    type("Directory", "~/src/lark");
    await press("Start");
    expect(waitsOn()).toBe("");
  });

  it("stays open under Escape while a start is on its way", async () => {
    open(() => new Promise(() => undefined));
    type("Directory", "~/src/lark");
    await press("Start");
    await act(async () => {
      const init = { key: "Escape", bubbles: true, cancelable: true };
      document.querySelector("[role=dialog]")?.dispatchEvent(new KeyboardEvent("keydown", init));
    });
    expect(dialogs()).toBe(1);
  });

  it("marks the field a refusal is about, and says why with it", async () => {
    const answers = [
      refused("invalid_request", "~/src/lrk does not exist"),
      refused("conflict", "another agent is named wren"),
      refused("launch_failed", "claude isn't installed"),
    ];
    for (const answer of answers) answer.catch(() => undefined);
    open(() => answers.shift());
    type("Directory", "~/src/lrk");
    type("Name", "wren");
    const seen = [];
    const focused = [];
    for (let i = 0; i < 3; i++) {
      await press("Start");
      seen.push([wrong("Directory"), wrong("Name")]);
      focused.push(
        ["Directory", "Name"].filter((label) => field(label) === document.activeElement),
      );
      button("Start")?.focus();
    }
    const fine = ["false", null];
    expect(focused).toEqual([["Directory"], ["Name"], []]);
    expect(seen).toEqual([
      [["true", "~/src/lrk does not exist"], fine],
      [fine, ["true", "another agent is named wren"]],
      [fine, fine],
    ]);
  });

  it("offers the three folders used last, and takes the one pressed", async () => {
    const { fake } = open(() => STARTED);
    used(fake, "/src/d", "/src/c", "/src/b", "/src/a");
    const offered = recent();
    await press("/src/c");
    expect([offered, field("Directory")?.value]).toEqual([
      ["/src/d", "/src/c", "/src/b"],
      "/src/c",
    ]);
  });

  it("asks for Solo's default name in no project", async () => {
    vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
    const { fake } = open(() => STARTED);
    type("Directory", "~/src/lark");
    await act(() => vi.advanceTimersByTimeAsync(300));
    const asked = fake.sent
      .filter((s) => s.type === "act")
      .filter((s) => s.path === "/v1/agents/default-name");
    expect(asked.map((s) => s.body)).toEqual([{ cwd: "~/src/lark", project: { none: true } }]);
  });

  it("shows the roles above a project's own from the top, where they fit with it", async () => {
    const { resize, scrolled } = layRoles(100);
    const { fake } = open(() => STARTED);
    saved(fake, "lark");
    await act(() => new Promise((resolve) => setTimeout(resolve, 0)));
    // The roles read since it opened make the list taller, which the page would say.
    resize(100);
    const solo = scrolled();
    await choose("lark");
    const fits = scrolled();
    resize(60);
    expect({ solo, fits, short: scrolled() }).toEqual({ solo: 50, fits: 0, short: 40 });
  });

  it("keeps the chosen role in view as the role list shrinks and as another is chosen", async () => {
    const { resize, scrolled } = layRoles(150);
    const anywhere = [roleOf("lead", "Lead"), roleOf("worker", "Worker")];
    open(
      () => STARTED,
      noAnswer,
      () => ({ ...ROLES, roles: anywhere }),
    );
    await act(() => new Promise((resolve) => setTimeout(resolve, 0)));
    const whole = scrolled();
    resize(100);
    const shrunk = scrolled();
    pickRole("worker");
    const shown = scrolled();
    pickRole("lead");
    expect({ whole, shrunk, shown, up: scrolled() }).toEqual({
      whole: 0,
      shrunk: 50,
      shown: 50,
      up: 0,
    });
  });

  it("starts in the project chosen, by its whole name, as a Worker", async () => {
    const { fake, launches } = open(() => STARTED, cardAt("lark, whole"));
    fleet(fake, [["lark", [1, 2]]]);
    await choose("lark");
    type("Directory", "~/src/lark");
    await press("Start");
    expect(launches().map((l) => [l.path, l.body])).toEqual([
      [
        "/v1/roles/worker/agents",
        { harness: "claude-code", cwd: "~/src/lark", project: "lark, whole" },
      ],
    ]);
  });

  it("starts in the folder a project's agents share, asking for none", async () => {
    const { fake, launches } = open(
      () => STARTED,
      () => card("lark", "/src/shared"),
    );
    fleet(fake, [["lark", [1, 2]]]);
    await choose("lark");
    const shown = [document.querySelector(".start-agent-where p")?.textContent, field("Directory")];
    await press("Start");
    expect([shown, launches().map((l) => l.body)]).toEqual([
      ["Starts in /src/shared", undefined],
      [expect.objectContaining({ cwd: "/src/shared", project: "lark" })],
    ]);
  });

  it("starts in the folder of the agents people started, whatever folders those agents started others in", async () => {
    const { fake } = open(() => STARTED, larkOf({ 1: card("lark", "/src/lark") }));
    fleet(fake, [["lark", [1, 2, 3]]]);
    await choose("lark");
    expect(document.querySelector(".start-agent-where p")?.textContent).toBe("Starts in /src/lark");
  });

  it("offers the folders of the agents people started before those of agents these started", async () => {
    const people = {
      1: card("lark", "/src/lark", "2026-07-01T00:00:00.000Z"),
      2: card("lark", "/src/other", "2026-07-02T00:00:00.000Z"),
    };
    const { fake } = open(() => STARTED, larkOf(people));
    fleet(fake, [["lark", [1, 2, 3, 4]]]);
    await choose("lark");
    const offered = [...document.querySelectorAll(".start-agent-recent button")];
    expect(offered.map(({ textContent }) => textContent)).toEqual([
      "/src/other",
      "/src/lark",
      expect.stringContaining("/wt/"),
    ]);
  });

  it("asks for a directory when not every agent of the project can be read", async () => {
    const reads = [() => refused("not_found", "no such agent"), () => card("lark, whole")];
    const { fake, launches } = open(
      () => STARTED,
      () => reads.shift()?.(),
    );
    fleet(fake, [["lark", [1, 2]]]);
    await choose("lark");
    expect(field("Directory")).toBeDefined();
    type("Directory", "/src/typed");
    await press("Start");
    expect([alerts(), launches().map((l) => l.body)]).toEqual([
      [],
      [expect.objectContaining({ cwd: "/src/typed", project: "lark, whole" })],
    ]);
  });

  it("lets the person change the folder a project's agents share", async () => {
    const { fake, launches } = open(
      () => STARTED,
      () => card("lark", "/src/shared"),
    );
    fleet(fake, [["lark", [1]]]);
    await choose("lark");
    await press("Change");
    const given = [field("Directory")?.value, document.activeElement === field("Directory")];
    expect(field("Directory")).toBeDefined();
    type("Directory", "/src/other");
    await press("Start");
    expect([given, launches().map((l) => l.body)]).toEqual([
      ["/src/shared", true],
      [expect.objectContaining({ cwd: "/src/other", project: "lark" })],
    ]);
  });

  it("says a start in a role was refused of the start, not of Directory", async () => {
    open(() => refused("invalid_request", "no role is defined as worker"));
    await press("Solo");
    pickRole("worker");
    type("Directory", "~/src/lark");
    await press("Start");
    expect([alerts(), wrong("Directory")]).toEqual([
      ["no role is defined as worker"],
      ["false", null],
    ]);
  });

  it("offers an agent of no project the roles that need none, and starts it in the one picked", async () => {
    const some = [roleOf("lead", "Lead", ["project"]), roleOf("worker", "Worker", ["another"])];
    const { launches } = open(
      () => STARTED,
      noAnswer,
      () => ({ ...ROLES, roles: some }),
    );
    await press("Solo");
    const offered = roles().map((input) => [input.value, input.disabled]);
    pickRole("worker");
    type("Directory", "~/src/lark");
    await press("Start");
    expect([offered, launches().map((l) => [l.path, l.body])]).toEqual([
      [
        ["lead", true],
        ["worker", false],
        ["", false],
      ],
      [
        [
          "/v1/roles/worker/agents",
          { harness: "claude-code", cwd: "~/src/lark", project: { none: true } },
        ],
      ],
    ]);
  });

  it("draws the icon and color a role's file gives it, whichever role that is, and none for Plain", async () => {
    const marked = { icon: "flask", color: "cyan" } as const;
    open(
      () => STARTED,
      noAnswer,
      () => rolesAnswer([roleDefinition("lead"), roleDefinition("worker", marked)]),
    );
    await press("Solo");
    const icons = roles().map((input) => {
      const icon = input.parentElement?.querySelector<HTMLElement>(".role-icon");
      return [input.value, icon?.dataset["color"]];
    });
    expect(icons).toEqual([
      ["lead", undefined],
      ["worker", "cyan"],
      ["", undefined],
    ]);
  });

  it("goes back to a project's own role, or Solo's, until the person picks one", async () => {
    const { fake } = open(
      () => STARTED,
      () => card("lark"),
    );
    await press("Solo");
    fleet(fake, [["lark", [1]]]);
    const seen = [role()];
    await choose("lark");
    seen.push(role());
    await choose("Solo");
    seen.push(role());
    pickRole("worker");
    await choose("lark");
    seen.push(role());
    expect(seen).toEqual(["", "worker", "", "worker"]);
  });

  it("leaves a picked role that needs a project for Solo, and says why it is off", async () => {
    const { fake } = open(() => STARTED, cardAt("lark"));
    fleet(fake, [["lark", [1]]]);
    await choose("lark");
    pickRole("lead");
    const seen = [[role(), needing(), rolesNote()]];
    await choose("Solo");
    seen.push([role(), needing(), rolesNote()]);
    await choose("lark");
    seen.push([role(), needing(), rolesNote()]);
    expect(seen).toEqual([
      ["lead", [], undefined],
      ["", ["Lead Needs a project What a lead does."], "Needs a project: Lead."],
      ["lead", [], undefined],
    ]);
  });

  it("starts a Plain agent on no instructions, in a project too", async () => {
    const { fake, launches } = open(() => STARTED, cardAt("lark"));
    fleet(fake, [["lark", [1, 2]]]);
    await choose("lark");
    pickRole("");
    type("Directory", "~/src/lark");
    await press("Start");
    expect(launches().map((l) => [l.path, l.body])).toEqual([
      [
        "/v1/agents",
        { harness: "claude-code", cwd: "~/src/lark", project: "lark", instructions: "none" },
      ],
    ]);
  });

  it("starts an agent in the permissions picked, in a role or in none", async () => {
    const { launches } = open(() => refused("unavailable", "busy"));
    type("Directory", "~/src/lark");
    await press("More");
    const offered = modes();
    pickMode("Plan only");
    const said = summary();
    await press("Start");
    pickRole("worker");
    await press("Start");
    expect([offered, said, launches().map((l) => [l.path, l.body])]).toEqual([
      ["Default", "Ask first", "Accept edits", "Plan only"],
      expect.stringContaining("Plain · permissions: Plan only"),
      [
        ["/v1/agents", expect.objectContaining({ permissionMode: "plan" })],
        ["/v1/roles/worker/agents", expect.objectContaining({ permissionMode: "plan" })],
      ],
    ]);
  });

  it("keeps the permissions picked for another harness that offers them", async () => {
    const { launches } = open(() => STARTED);
    type("Directory", "~/src/lark");
    await press("More");
    pickMode("Ask first");
    await press("Fewer options");
    pickHarness("codex");
    const said = [summary(), notice()];
    await press("Start");
    expect([said, launches().map((l) => l.body)]).toEqual([
      [expect.stringContaining("Codex · Plain · permissions: Ask ·"), ""],
      [expect.objectContaining({ harness: "codex", permissionMode: "ask" })],
    ]);
  });

  it("says that a harness lacks the permissions picked, and starts in its default", async () => {
    const { launches } = open(() => STARTED);
    type("Directory", "~/src/lark");
    await press("More");
    pickMode("Plan only");
    await press("Fewer options");
    pickHarness("codex");
    const said = [summary(), notice()];
    await press("Start");
    expect([said, launches().map((l) => "permissionMode" in l.body)]).toEqual([
      [
        expect.not.stringContaining("permissions"),
        "Codex has no “Plan only”, so its permissions are Default.",
      ],
      [false],
    ]);
  });

  it("takes up the permissions picked again, back at the harness that offers them", async () => {
    open(() => STARTED);
    await press("More");
    pickMode("Plan only");
    pickHarness("codex");
    pickHarness("claude-code");
    expect([summary(), notice()]).toEqual([expect.stringContaining("permissions: Plan only"), ""]);
  });

  it("gives a start in other permissions a key of its own", async () => {
    const { launches } = open(() => refused(null, "couldn't reach the daemon"));
    type("Directory", "~/src/lark");
    await press("More");
    await press("Start");
    pickMode("Plan only");
    await press("Start");
    expect(new Set(launches().map((l) => l.key)).size).toBe(2);
  });

  it("keeps the permissions picked as More folds, and starts in them", async () => {
    const { launches } = open(() => STARTED);
    type("Directory", "~/src/lark");
    await press("More");
    pickMode("Accept edits");
    await press("Fewer options");
    const folded = modes();
    await press("Start");
    expect([folded, launches().map((l) => l.body)]).toEqual([
      [],
      [expect.objectContaining({ permissionMode: "acceptEdits" })],
    ]);
  });

  it("starts on the model picked, folded or not, in a role or in none", async () => {
    const { launches, fake } = open(() => refused("unavailable", "busy"), pastOf);
    type("Directory", "~/src/lark");
    await press("More");
    pickModel("opus");
    await press("Fewer options");
    const said = summary();
    await press("Start");
    pickRole("worker");
    await press("More");
    const shown = document.querySelector("select")?.value;
    await press("Start");
    expect([said, shown, launches().map((l) => [l.path, l.body])]).toEqual([
      expect.stringContaining("Plain · model: Opus ·"),
      "opus",
      [
        ["/v1/agents", expect.objectContaining({ model: "opus" })],
        ["/v1/roles/worker/agents", expect.objectContaining({ model: "opus" })],
      ],
    ]);
    expect(modelReads(fake)).toBe(1);
  });

  it("asks for the models again once a list has failed, when asked to", async () => {
    const lists = [refused("unavailable", "it exited with 1"), { models: MODELS }];
    open(() => STARTED, failingFirst(lists));
    await press("More");
    const before = document.querySelectorAll("option").length;
    await press("Ask for its models again");
    expect([
      before,
      document.querySelectorAll("option").length,
      document.activeElement?.tagName,
    ]).toEqual([1, 2, "SELECT"]);
  });

  it("gives a start on another model a key of its own", async () => {
    const { launches } = open(() => refused(null, "couldn't reach the daemon"), pastOf);
    type("Directory", "~/src/lark");
    await press("More");
    await press("Start");
    pickModel("opus");
    await press("Start");
    expect(new Set(launches().map((l) => l.key)).size).toBe(2);
  });

  it("starts an agent through the launcher picked, on a model of the launcher's own", async () => {
    const { launches } = openWith([listedLauncher()]);
    await settled();
    type("Directory", "~/src/lark");
    await press("More");
    pickHarness("launcher claude-gateway");
    pickModel("some-model");
    const said = summary();
    await press("Start");
    expect([said, launches().map((l) => l.body)]).toEqual([
      expect.stringContaining("claude-gateway · Plain · model: some-model"),
      [
        expect.objectContaining({
          harness: "claude-code",
          launcher: "claude-gateway",
          launcherDigest: "a".repeat(64),
          model: "some-model",
        }),
      ],
    ]);
  });

  it("says a pending start through a launcher may need a sign-in, and never another's install", async () => {
    const said = [];
    for (const phase of ["launching", "installing"] as const) {
      const { fake } = openWith([listedLauncher({ harness: "codex" })], never);
      await settled();
      oneStarts(fake, phase);
      type("Directory", "~/src/lark");
      pickHarness("launcher claude-gateway");
      await press("Start");
      said.push(waitsOn());
      unmount();
    }
    expect(said).toEqual([
      "Starting Codex through claude-gateway. If it needs you to sign in, run the launcher's command once in a terminal.",
      "",
    ]);
  });

  it("says nothing of a launcher's start to one of the harness alone", async () => {
    const { fake } = open(never);
    oneStarts(fake, "launching");
    type("Directory", "~/src/lark");
    pickHarness("codex");
    await press("Start");
    expect(waitsOn()).toBe("");
  });

  it("says what a launcher runs, and that agents can use it too unless its person has started it", async () => {
    const said = [];
    for (const started of ["no", "changed", "yes"] as const) {
      openWith([listedLauncher({ started })]);
      await settled();
      const before = launcherWords();
      pickHarness("launcher claude-gateway");
      said.push([...before, ...launcherWords()]);
      unmount();
    }
    const runs = "Claude Code, started with wrapper claude.";
    const lets = "Once you start it, your agents can use it too.";
    expect(said).toEqual([
      ["", `${runs} ${lets}`],
      ["", `${runs} The launcher has changed since you last started it. ${lets}`],
      ["", runs],
    ]);
  });

  it("offers a launcher that can't be used greyed, with why, and says nothing without launchers", async () => {
    const said = [];
    const why = "old-wrapper isn't on the PATH agents start with";
    for (const launchers of [[listedLauncher({ name: "old", problem: why })], []]) {
      openWith(launchers);
      await settled();
      said.push([harnessChoices(), launcherWords()]);
      unmount();
    }
    const alone = [
      ["Claude Code", true],
      ["Codex", true],
    ];
    expect(said).toEqual([
      [
        [...alone, ["old", false]],
        ["", `old can't be used: ${why}.`],
      ],
      [alone, []],
    ]);
  });

  it("says why no launcher is offered when they can't be read, or none in the file can", async () => {
    const said = [];
    for (const answer of [
      () => refused("unavailable", "Bazhen is busy."),
      () => ({ launchers: [], problem: "launchers is a table" }),
    ]) {
      open(() => STARTED, pastOf, undefined, answer);
      await settled();
      said.push(launcherWords().at(-1));
      unmount();
    }
    expect(said).toEqual([
      "Couldn't read the launchers: Bazhen is busy.",
      "The launchers in config.toml can't be used: launchers is a table",
    ]);
  });

  it("starts nothing once a restarted daemon no longer names the launcher picked", async () => {
    const lists = [[listedLauncher()], []];
    const { fake } = open(
      () => STARTED,
      pastOf,
      undefined,
      () => ({
        launchers: lists.shift(),
        problem: null,
      }),
    );
    await settled();
    type("Directory", "~/src/lark");
    pickHarness("launcher claude-gateway");
    const before = button("Start")?.disabled;
    await act(async () => fake.up());
    await settled();
    expect([before, button("Start")?.disabled, launcherWords().at(-1)]).toEqual([
      false,
      true,
      "claude-gateway can't be used: config.toml no longer names it.",
    ]);
  });

  it("shows what the launcher has become once a start through it as it was is refused", async () => {
    const lists = [
      listedLauncher({ started: "yes", digest: "1".repeat(64) }),
      listedLauncher({ started: "changed", digest: "2".repeat(64), command: ["moved", "claude"] }),
    ];
    const why = "the launcher claude-gateway runs `moved claude` now";
    const { launches } = open(
      () => refused("launcher_changed", why),
      pastOf,
      undefined,
      () => ({ launchers: [lists.shift()], problem: null }),
    );
    await settled();
    type("Directory", "~/src/lark");
    type("Name", "wren");
    pickHarness("launcher claude-gateway");
    const before = launcherWords().at(-1);
    await press("Start");
    await settled();
    const said = [before, launcherWords().at(-1), alerts()];
    await press("Start");
    expect([said, launches().map((l) => l.body)]).toEqual([
      [
        "Claude Code, started with wrapper claude.",
        expect.stringContaining(
          "moved claude. The launcher has changed since you last started it.",
        ),
        [why],
      ],
      [
        expect.objectContaining({ launcherDigest: "1".repeat(64) }),
        expect.objectContaining({ launcherDigest: "2".repeat(64) }),
      ],
    ]);
  });

  it("sends an unanswered start again as it was though its launcher has changed since", async () => {
    const lists = [
      listedLauncher({ digest: "1".repeat(64) }),
      listedLauncher({ digest: "2".repeat(64) }),
    ];
    const { fake, launches } = open(
      () => refused("unavailable", "Bazhen is restarting."),
      pastOf,
      undefined,
      () => ({ launchers: [lists.shift()], problem: null }),
    );
    await settled();
    type("Directory", "~/src/lark");
    pickHarness("launcher claude-gateway");
    await press("Start");
    await act(async () => fake.up());
    await settled();
    await press("Start");
    const [first, second] = launches();
    expect([first?.key === second?.key, first?.body, second?.body]).toEqual([
      true,
      expect.objectContaining({ launcherDigest: "1".repeat(64) }),
      expect.objectContaining({ launcherDigest: "1".repeat(64) }),
    ]);
  });

  it("says a refusal of a launcher of the start as a whole, not of its directory", async () => {
    const why = "the launcher claude-gateway can't be used";
    openWith([listedLauncher()], () => refused("invalid_request", why));
    await settled();
    type("Directory", "~/src/lark");
    pickHarness("launcher claude-gateway");
    await press("Start");
    expect([wrong("Directory"), alerts()]).toEqual([["false", null], [why]]);
  });

  it("doesn't say that a launcher waits on its harness's install, which it doesn't use", async () => {
    const { fake } = openWith([listedLauncher()], never);
    await settled();
    oneStarts(fake, "installing", [], "claude-code");
    type("Directory", "~/src/lark");
    pickHarness("launcher claude-gateway");
    await press("Start");
    expect(notice()).toBe("");
  });

  it("says that a launcher lacks the model picked, and starts on the launcher's default", async () => {
    openWith([listedLauncher()]);
    await settled();
    await press("More");
    pickModel("opus");
    pickHarness("launcher claude-gateway");
    const dropped = notice();
    pickModel("some-model");
    pickHarness("claude-code");
    expect([dropped, notice()]).toEqual([
      "Opus is Claude Code's, so the model is Default.",
      "some-model is claude-gateway's, so the model is Default.",
    ]);
  });

  it("says that another harness lacks the model picked, and starts on its default", async () => {
    const { launches } = open(() => STARTED, pastOf);
    type("Directory", "~/src/lark");
    await press("More");
    pickModel("opus");
    pickHarness("codex");
    const said = [summary(), notice()];
    await press("Start");
    expect([said, launches().map((l) => "model" in l.body)]).toEqual([
      [expect.not.stringContaining("model"), "Opus is Claude Code's, so the model is Default."],
      [false],
    ]);
  });

  it("says both when another harness lacks the permissions and the model picked", async () => {
    open(() => STARTED, pastOf);
    await press("More");
    pickMode("Plan only");
    pickModel("opus");
    pickHarness("codex");
    expect(notice()).toBe(
      "Codex has no “Plan only”, so its permissions are Default. " +
        "Opus is Claude Code's, so the model is Default.",
    );
  });

  it("names a dropped model by its id too when another has its name", async () => {
    const models = [...MODELS, { id: "opus-1m", name: "Opus", description: null }];
    open(
      () => STARTED,
      () => ({ sessions: [PAST], models }),
    );
    await press("More");
    pickModel("opus-1m");
    pickHarness("codex");
    expect(notice()).toBe("Opus (opus-1m) is Claude Code's, so the model is Default.");
  });

  it("goes on from the folder's last conversation when it is picked", async () => {
    vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
    const { launches } = open(() => STARTED, pastOf);
    type("Directory", "~/src/lark");
    act(() => button("More")?.click());
    await settle();
    pickConversation("Continue the last one");
    const said = summary();
    act(() => button("Start")?.click());
    expect([said, launches().map((l) => l.body)]).toEqual([
      expect.stringContaining("past conversation"),
      [expect.objectContaining({ cwd: "~/src/lark", session: PAST.id })],
    ]);
  });

  it("starts afresh when Start fresh is picked again, with a key of its own", async () => {
    vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
    const { launches } = open(
      () => refused(null, "couldn't reach the daemon"),
      () => ({ sessions: [PAST] }),
    );
    type("Directory", "~/src/lark");
    act(() => button("More")?.click());
    await settle();
    pickConversation("Continue the last one");
    await act(async () => button("Start")?.click());
    pickConversation("Start fresh");
    await act(async () => button("Start")?.click());
    expect([
      launches().map((l) => "session" in l.body),
      new Set(launches().map((l) => l.key)).size,
    ]).toEqual([[true, false], 2]);
  });

  it("reads the conversations again when the one picked has gone, and keeps the rest", async () => {
    vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
    const { launches } = open(
      () => refused("not_found", "claude-code lists no such session"),
      listing([PAST], [{ ...PAST, title: "Older" }]),
    );
    type("Directory", "~/src/lark");
    type("Name", "wren");
    act(() => button("More")?.click());
    await settle();
    pickConversation("Continue the last one");
    await act(async () => button("Start")?.click());
    await settle();
    expect([launches().length, alerts(), summary(), conversationWords()]).toEqual([
      1,
      ["claude-code lists no such session"],
      "wren · Claude Code · Plain · ~/src/lark",
      expect.stringContaining("The last one: Older"),
    ]);
  });

  it("says how the project chosen stands before the conversation picked", async () => {
    vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
    const project = Promise.withResolvers<unknown>();
    const { fake } = open(() => STARTED, besidePast(project.promise));
    fleet(fake, [["lark", [1]]]);
    type("Directory", "~/src/lark");
    act(() => button("More")?.click());
    await settle();
    pickConversation("Continue the last one");
    const said = [conversationWords()];
    vi.useRealTimers();
    await choose("lark");
    said.push(conversationWords());
    await act(async () => project.reject(new Error("no answer")));
    said.push(conversationWords());
    expect(said).toEqual([
      "Goes on from a copy of: Fix the parser",
      "Reading the project first…",
      "The project couldn't be read, so its conversations aren't looked for.",
    ]);
  });

  it("goes on from a conversation only in its own folder and harness", async () => {
    vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
    open(() => STARTED, pastOf);
    type("Directory", "~/src/lark");
    act(() => button("More")?.click());
    await settle();
    pickConversation("Continue the last one");
    const seen = [summary()];
    type("Directory", "~/src/wren");
    seen.push(summary());
    await settle();
    pickConversation("Continue the last one");
    seen.push(summary());
    pickHarness("codex");
    seen.push(summary());
    pickHarness("claude-code");
    seen.push(summary());
    expect(seen.map((line) => line?.includes("past conversation"))).toEqual([
      true,
      false,
      true,
      false,
      true,
    ]);
  });

  it("says why the roles can't be read, and still starts an agent of none", async () => {
    const { launches } = open(
      () => STARTED,
      noAnswer,
      () => refused("internal", "no config folder"),
    );
    await press("Solo");
    const said = [alerts(), roles().length];
    type("Directory", "~/src/lark");
    await press("Start");
    expect([...said, launches().map((l) => l.path)]).toEqual([
      [expect.stringContaining("no config folder")],
      1,
      ["/v1/agents"],
    ]);
  });

  it("starts an agent of none at once while it is still reading the roles, and says it is", async () => {
    const { launches } = open(
      () => STARTED,
      noAnswer,
      () => new Promise(() => undefined),
    );
    await press("Solo");
    const said = rolesWait();
    type("Directory", "~/src/lark");
    await press("Start");
    expect([said, launches().map((l) => l.path)]).toEqual(["Reading the roles…", ["/v1/agents"]]);
  });

  it("reads the roles again once they couldn't be read, when asked to", async () => {
    const late = Promise.withResolvers<unknown>();
    const first = refused("unavailable", "Bazhen is too busy to answer right now.");
    let answer: Promise<unknown> = first;
    open(
      () => STARTED,
      noAnswer,
      () => answer,
    );
    await press("Solo");
    answer = late.promise;
    const failed = [alerts(), rolesWait()];
    await press("Read the roles again");
    const again = [alerts(), rolesWait(), button("Read the roles again")];
    const focused = document.activeElement?.closest(".start-agent-role")?.textContent;
    await act(async () => late.resolve(ROLES));
    expect([failed, again, focused, roles().map(({ value }) => value), rolesWait()]).toEqual([
      [["Couldn't read the roles: Bazhen is too busy to answer right now."], undefined],
      [[], "Reading the roles…", undefined],
      expect.stringContaining("Plain"),
      ["lead", "worker", ""],
      undefined,
    ]);
  });

  it("stops each read but the page's of the roles as it closes, and an agent's project as another is chosen", async () => {
    const { fake } = open(() => STARTED, never, never);
    await press("More");
    fleet(fake, [
      ["lark", [1]],
      ["wren", [2]],
    ]);
    await choose("lark");
    await choose("wren");
    const before = stopped(fake);
    await press("Cancel");
    expect([before, stopped(fake)]).toEqual([
      ["/v1/roles", cardPath(1)],
      ["/v1/launchers", "/v1/roles", "/v1/harnesses/claude-code/models", cardPath(1), cardPath(2)],
    ]);
  });

  it("keeps the role picked while the roles were being read, once they are", async () => {
    const late = Promise.withResolvers<unknown>();
    const { fake } = open(
      () => STARTED,
      () => card("lark"),
      () => late.promise,
    );
    fleet(fake, [["lark", [1]]]);
    await choose("lark");
    const before = role();
    pickRole("");
    await act(async () => late.resolve(ROLES));
    expect([before, roles().length, role()]).toEqual([undefined, 3, ""]);
  });

  it("starts an agent at the room the page last gave a terminal, a try again under its key", async () => {
    const replies = [() => refused(null, "no answer"), () => STARTED];
    const { launches, streams } = open(() => replies.shift()?.());
    await press("Solo");
    type("Directory", "~/src/lark");
    keepLastRoom(streams, { cols: 132, rows: 43 });
    await press("Start");
    keepLastRoom(streams, { cols: 90, rows: 30 });
    await press("Start");
    const [first, again] = launches();
    expect([first?.body, again?.body, again?.key]).toEqual([
      expect.objectContaining({ cols: 132, rows: 43 }),
      expect.objectContaining({ cols: 90, rows: 30 }),
      first?.key,
    ]);
  });

  it("can't start in a project until the roles are read", async () => {
    const { fake } = open(
      () => STARTED,
      () => card("lark"),
      () => new Promise(() => undefined),
    );
    fleet(fake, [["lark", [1]]]);
    type("Directory", "~/src/lark");
    const solo = button("Start")?.disabled;
    await choose("lark");
    expect([solo, button("Start")?.disabled]).toEqual([false, true]);
  });

  it("can't start in a project whose name can't be read whole, and says why", async () => {
    const answers = [() => card("l".repeat(1024)), () => refused("not_found", "no such agent")];
    const seen = [];
    for (const answer of answers) {
      const { fake } = open(() => STARTED, answer);
      fleet(fake, [["lark", [1]]]);
      type("Directory", "~/src/lark");
      await choose("lark");
      seen.push([alerts(), button("Start")?.disabled]);
      unmount();
    }
    expect(seen).toEqual([
      [[expect.stringContaining("too long")], true],
      [[expect.stringContaining("no such agent")], true],
    ]);
  });

  it("starts in the project chosen last, though an earlier one's name comes later", async () => {
    const first = Promise.withResolvers<unknown>();
    const names = [first.promise, card("fern")];
    const { fake, launches } = open(
      () => STARTED,
      () => names.shift(),
    );
    fleet(fake, [
      ["lark", [1]],
      ["fern", [2]],
    ]);
    await choose("lark");
    await choose("fern");
    await act(async () => first.resolve(card("lark")));
    await press("Start");
    expect(launches().map((l) => l.body)).toEqual([expect.objectContaining({ project: "fern" })]);
  });

  it("leaves out agents of no name's project, and says why one with none live is off", async () => {
    const { fake } = open(() => STARTED);
    fleet(fake, [
      ["lark", [1]],
      ["", [2]],
    ]);
    fleet(fake, [
      ["", [2]],
      ["fern", [3]],
    ]);
    await press("Project: ");
    const offered = projectRows().map((row) => [
      row.textContent.trim(),
      row.getAttribute("aria-disabled"),
    ]);
    expect(offered).toEqual([
      ["Solo No project: pick a directory", null],
      ["New project Name it and pick its folder", null],
      ["fern 1 agent", null],
      [expect.stringMatching(/^lark No live agent/), "true"],
    ]);
  });

  it("starts in a saved project no agent is in, in its folder, as a Worker", async () => {
    const { fake, launches } = open(() => STARTED);
    saved(fake, "lark");
    await choose("lark");
    const where = document.querySelector(".start-agent-where")?.textContent;
    await press("Start");
    expect([where, launches()]).toEqual([
      expect.stringContaining("Starts in /saved/lark"),
      [
        expect.objectContaining({
          path: "/v1/roles/worker/agents",
          body: { harness: "claude-code", cwd: "/saved/lark", project: "lark" },
        }),
      ],
    ]);
  });

  it("starts in a saved project's own folder, though its agents are in others", async () => {
    const { fake, launches } = open(() => STARTED, cardAt("lark"));
    fleet(fake, [["lark", [1, 2]]]);
    saved(fake, "lark");
    await choose("lark");
    await press("Start");
    expect(launches().map((l) => l.body)).toEqual([
      expect.objectContaining({ cwd: "/saved/lark", project: "lark" }),
    ]);
  });

  it("opens on the project it is given, read as one chosen is, with Solo still to choose", async () => {
    const { fake, launches } = open(
      () => STARTED,
      () => card("lark"),
    );
    fleet(fake, [["lark", [1]]]);
    await press("Cancel");
    await press("Beside");
    const opened = button("Project: ")?.textContent;
    await press("Start");
    await press("Beside");
    await choose("Solo");
    expect([opened, launches().map((l) => l.body), button("Project: ")?.textContent]).toEqual([
      "Project: lark",
      [{ harness: "claude-code", cwd: "/src/lark", project: "lark" }].map((body) =>
        expect.objectContaining(body),
      ),
      "Project: Solo · no project",
    ]);
  });

  it("saves a new project, then starts in it, as a Worker", async () => {
    const { fake, launches } = open(() => STARTED, saving(MADE));
    await fillNew("  Lark ", "~/lark");
    await press("Start");
    expect([saves(fake).map((s) => s.body), launches()]).toEqual([
      [{ name: "Lark", folder: "~/lark" }],
      [
        expect.objectContaining({
          path: "/v1/roles/worker/agents",
          body: { harness: "claude-code", cwd: "~/lark", project: "Lark" },
        }),
      ],
    ]);
  });

  it("can't start a new project with no name", async () => {
    open(() => STARTED);
    await fillNew(" ", "~/lark");
    expect(button("Start")?.disabled).toBe(true);
  });

  it("asks nothing for a new project named as one in the list, in any case, and says so", async () => {
    const { fake, launches } = open(() => STARTED, saving(MADE));
    saved(fake, "Lark");
    await fillNew("lark", "~/lark");
    await press("Start");
    expect([wrong("Project name"), saves(fake), launches()]).toEqual([
      ["true", "Lark is already in the list."],
      [],
      [],
    ]);
  });

  it("asks nothing when Start is pressed with fields wrong, and goes to the first of them", async () => {
    vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"], shouldAdvanceTime: true });
    const { fake, launches } = open(() => STARTED, wrongFolder);
    saved(fake, "Lark");
    await fillNew("lark", "/lark");
    type("Name", "two words");
    void leave("Directory");
    await settle();
    const labels = ["Project name", "Directory", "Name"];
    const focused = () => labels.filter((label) => field(label) === document.activeElement);
    await press("Start");
    const first = [alerts().length, focused()];
    type("Project name", "wren");
    await press("Start");
    expect([first, focused(), saves(fake), launches()]).toEqual([
      [3, ["Project name"]],
      ["Directory"],
      [],
      [],
    ]);
  });

  it("says a new project's name is taken once its field is left, and not while it is typed", async () => {
    const { fake } = open(() => STARTED);
    saved(fake, "Lark");
    await fillNew("lark", "~/lark");
    const typing = alerts();
    void leave("Project name");
    expect([typing, wrong("Project name")]).toEqual([[], ["true", "Lark is already in the list."]]);
  });

  it.each([
    ["conflict", "there is a project named Lark already", "Project name"],
    ["invalid_request", "folder: /lark does not exist", "Directory"],
  ])("says a save refused as %s on its field, and starts nothing", async (code, why, label) => {
    const { launches } = open(
      () => STARTED,
      saving(() => refused(code, why)),
    );
    await fillNew("lark", "/lark");
    await press("Start");
    expect([wrong(label), alerts(), launches()]).toEqual([["true", why], [why], []]);
  });

  it("stands on the project saved when its agent doesn't start, and only starts again", async () => {
    const replies = [() => refused("launch_failed", "no claude"), () => STARTED];
    const { fake, launches } = open(() => replies.shift()?.(), saving(MADE));
    await fillNew("Lark", "~/lark");
    await press("Start");
    const said = [
      alerts(),
      button("Project: ")?.textContent,
      document.querySelector(".start-agent-where")?.textContent,
      document.activeElement?.textContent,
    ];
    await press("Start");
    const [first, again] = launches();
    expect([said, saves(fake).length, again]).toEqual([
      [
        ["Saved Lark, but its agent didn't start: no claude"],
        "Project: Lark",
        expect.stringContaining("Starts in ~/lark"),
        "Start",
      ],
      1,
      { ...first, key: again?.key },
    ]);
  });

  it("says a new project's agent may have started where that isn't known, and asks for the same one", async () => {
    const { fake, launches } = open(() => refused(null, "no answer"), saving(MADE));
    await fillNew("Lark", "~/lark");
    await press("Start");
    const said = alerts();
    saved(fake, "Lark");
    await press("Start");
    const [first, again] = launches();
    expect([said, again, saves(fake).length]).toEqual([
      [
        expect.stringMatching(
          /^Saved Lark\. Its agent may have started: .* second one\. no answer$/,
        ),
      ],
      first,
      1,
    ]);
  });

  it("stands on a new project once the list has it, though its save wasn't answered", async () => {
    const { fake, launches } = open(
      () => STARTED,
      saving(() => refused(null, "no answer")),
    );
    await fillNew("Lark", "~/lark");
    await press("Start");
    const before = alerts();
    saved(fake, "Lark");
    const after = [alerts(), button("Project: ")?.textContent, document.activeElement?.textContent];
    await press("Start");
    expect([before, after, saves(fake).length, launches().map((l) => l.body)]).toEqual([
      ["no answer"],
      [
        ["Saved Lark, but its agent isn't started yet. Press Start to start it."],
        "Project: Lark",
        "Start",
      ],
      1,
      [expect.objectContaining({ cwd: "/saved/Lark", project: "Lark" })],
    ]);
  });

  it("says a project was saved after all, once another name is typed for it", async () => {
    const { fake } = open(
      () => STARTED,
      saving(() => refused(null, "no answer")),
    );
    await fillNew("Lark", "~/lark");
    await press("Start");
    type("Project name", "Wren");
    saved(fake, "Lark");
    expect([
      button("Project: ")?.textContent,
      document.querySelector(".start-agent [role=status]")?.textContent,
    ]).toEqual(["Project: New project", "Lark was saved, and is in the list."]);
  });

  it("doesn't call a new project's name taken while it is being saved and started", async () => {
    const { fake } = open(() => new Promise(() => undefined), saving(MADE));
    await fillNew("Lark", "~/lark");
    await press("Start");
    saved(fake, "Lark");
    void leave("Project name");
    expect(alerts()).toEqual([]);
  });

  it("leaves someone who went elsewhere during a new project's save where they are", async () => {
    const save = Promise.withResolvers<typeof MADE>();
    open(
      () => STARTED,
      saving(() => save.promise),
    );
    await fillNew("Lark", "~/lark");
    await press("Start");
    window.history.replaceState(null, "", "/tasks");
    save.resolve(MADE);
    await act(() => new Promise((resolve) => setTimeout(resolve, 0)));
    expect([window.location.pathname, dialogs()]).toEqual(["/tasks", 0]);
  });

  it("gives an unanswered save the same key when tried again unchanged, and another its own", async () => {
    const { fake } = open(
      () => STARTED,
      saving(() => refused(null, "")),
    );
    await fillNew("lark", "~/lark");
    await press("Start");
    await press("Start");
    type("Project name", "wren");
    await press("Start");
    const [first, again, other] = saves(fake).map((s) => s.key);
    expect([again === first, other === first]).toEqual([true, false]);
  });

  it("says a folder is wrong once Directory is left, before any start", async () => {
    vi.useFakeTimers();
    const { launches } = open(() => STARTED, wrongFolder);
    // The dialog takes focus as it opens, which leaves the field too.
    await settle();
    type("Directory", "/lark");
    await settle();
    const typing = alerts();
    void leave("Directory");
    expect([typing, wrong("Directory"), launches()]).toEqual([
      [],
      ["true", "/lark does not exist"],
      [],
    ]);
  });

  it("says at once that a saved project's folder has gone", async () => {
    vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"], shouldAdvanceTime: true });
    const { fake } = open(() => STARTED, wrongFolder);
    saved(fake, "lark");
    await choose("lark");
    await settle();
    expect(alerts()).toEqual(["/lark does not exist"]);
  });

  it("offers a project its own agents' folders, the last started in first, each once", async () => {
    const cards = [
      card("lark", "/src/lark", "2026-12-20T10:01:00Z"),
      card("lark", "/src/wren", "2026-12-20T10:03:00Z"),
      card("lark", "/src/lark", "2026-12-20T10:02:00Z"),
    ];
    const { fake } = open(
      () => STARTED,
      () => cards.shift(),
    );
    fleet(fake, [["lark", [1, 2, 3]]]);
    used(fake, "/src/mine");
    const solo = recent();
    await choose("lark");
    const offered = recent();
    await press("/src/lark");
    expect([solo, offered, field("Directory")?.value]).toEqual([
      ["/src/mine"],
      ["/src/wren", "/src/lark"],
      "/src/lark",
    ]);
  });

  it("reads the newest agents of a project that has many", async () => {
    const { fake } = open(() => STARTED, cardAt("lark"));
    fleet(fake, [["lark", Array.from({ length: 13 }, (_, i) => i + 1)]]);
    await choose("lark");
    const read = fake.sent.flatMap(viewRead);
    expect([read.length, read.some((path) => path.endsWith(wireId("agent", 1)))]).toEqual([
      12,
      false,
    ]);
  });

  it("follows the folders last used for Solo and a new project, not for one with agents", async () => {
    const { fake } = open(() => STARTED, cardAt("lark"));
    fleet(fake, [["lark", [1, 2]]]);
    const solo = following(fake);
    await choose("lark");
    const live = following(fake);
    await choose("New project");
    expect([solo, live, following(fake)]).toEqual([1, 0, 1]);
  });

  it("starts from an empty form each time it opens", async () => {
    open(() => STARTED);
    type("Directory", "~/src/lark");
    await press("Cancel");
    const closed = dialogs();
    await press("Again");
    expect([closed, field("Directory")?.value]).toEqual([0, ""]);
  });
});
