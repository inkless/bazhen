// @vitest-environment happy-dom
import type { HarnessId, StartPhase } from "@bazhen/protocol/web";
import { act, createElement, Fragment, useState } from "react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { listedLauncher, wireCard, wireId } from "../agent/agent.fixture.ts";
import { mounted } from "../needs-you/needs.fixture.ts";
import { type Project, ProjectsProvider, useProjects } from "../../shell/project.tsx";
import { type Groups, projectsBody, rowsBody } from "../../shell/projects.fixture.ts";
import { keepLastRoom } from "../../terminal/last-room.ts";
import { StreamsContext } from "../../terminal/streams.ts";
import { presetDefinition, presetsAnswer } from "../../subjects/presets.fixture.ts";
import { fakeStreams } from "../../terminal/terminal.fixture.ts";
import {
  choices,
  choiceWords,
  choose as chooseOf,
  openSelect,
  press as pressChoice,
  selectButton,
} from "../select.fixture.ts";
import { StartAgent } from "./StartAgent.tsx";

const { mount, unmount } = mounted();
afterEach(() => {
  unmount();
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
  vi.useRealTimers();
  read.length = 0;
});

const ID = wireId("agent", 4);
const STARTED = { agentId: ID, terminalId: null, eventIds: [] };

const refused = (code: string | null, message: string) =>
  Promise.reject(Object.assign(new Error(message), { problem: { code, message } }));

const WILLOW = { id: wireId("proj", 3), name: "willow", folder: "/willow" };

/** What the person went to read, in order: a preset's key, or undefined for every preset. */
const read: (string | undefined)[] = [];

/**
 * The dialog, open, three buttons that open it again, on no project, on the current one and asking
 * for one, and one that has just made a project.
 */
function Opened() {
  const [isOpen, setOpen] = useState(true);
  const [isAside, setAside] = useState(false);
  const { current, add } = useProjects();
  const [project, setProject] = useState<Project | undefined>();
  const [asksProject, setAsks] = useState(false);
  const opener = (label: string, on: Project | undefined, asks = false) => {
    const onClick = () => {
      setProject(on);
      setAsks(asks);
      setOpen(true);
    };
    return createElement("button", { type: "button", onClick }, label);
  };
  const dialog = createElement(StartAgent, {
    isOpen,
    project,
    asksProject,
    isAside,
    onRead: (key) => {
      read.push(key);
      setAside(true);
    },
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
    opener("Asking", undefined, true),
    createElement("button", { type: "button", onClick: () => add(WILLOW) }, "Just made"),
    createElement("button", { type: "button", onClick: () => setAside(false) }, "Back to it"),
    dialog,
  );
}
const Page = () => createElement(ProjectsProvider, null, createElement(Opened));

const noAnswer = () => refused("unavailable", "");

const PRESETS = presetsAnswer([presetDefinition("lead"), presetDefinition("worker")]);

const LAUNCH = /^\/v1\/(?:presets\/[^/]+\/)?agents$/;

/**
 * Draws the page; each launch is answered by `reply`, the presets by `presets`, the launchers by
 * `launchers`, and all else by `others`, given its path.
 */
function open(
  reply: () => unknown,
  others: (path: string) => unknown = noAnswer,
  presets: () => unknown = () => PRESETS,
  launchers: () => unknown = () => ({ launchers: [], problem: null }),
) {
  window.history.replaceState(null, "", "/needs-you");
  const answer = (path: string) => {
    if (LAUNCH.test(path)) return reply();
    if (path === "/v1/launchers") return launchers();
    return path === "/v1/presets" ? presets() : others(path);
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
  s.type === "get" && !["/v1/presets", "/v1/launchers"].includes(s.path) ? [s.path] : [];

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

/** The button `label` names whole, as Start beside Start with, or else the first it begins. */
const button = (label: string) => {
  const all = [...document.querySelectorAll<HTMLButtonElement>("button")];
  return (
    all.find((b) => b.textContent === label) ?? all.find((b) => b.textContent?.startsWith(label))
  );
};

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

/** Answers the fleet's view with the live agents of `groups`, and the projects' with their names. */
function fleet(fake: ReturnType<typeof open>["fake"], groups: Groups) {
  projects(fake, ...groups.map(([name]) => name));
  const asked = fake.sent.filter((s) => s.type === "open").filter((s) => s.view === "agents");
  for (const { sub } of asked) act(() => fake.view(sub, projectsBody(groups)));
}

/** Answers the projects' view with a refusal. */
function failProjects(fake: ReturnType<typeof open>["fake"]) {
  const asked = fake.sent.flatMap((s) =>
    s.type === "open" && s.view === "work.projects" ? [s.sub] : [],
  );
  for (const sub of asked) act(() => fake.gone(sub, "unknown_view"));
}

/** Refuses the folder of a start to come, and answers nothing else. */
const wrongFolder = (path: string) =>
  path.endsWith("/default-name") ? refused("invalid_request", "/lark does not exist") : noAnswer();
const leave = (label: string) =>
  act(() => field(label)?.dispatchEvent(new FocusEvent("focusout", { bubbles: true })));

/** Answers the projects' view with `names`, each in a folder of its name, and No project. */
function projects(fake: ReturnType<typeof open>["fake"], ...names: string[]) {
  const body = rowsBody(names.map((name, i) => [i + 1, name] as const));
  const asked = fake.sent.flatMap((s) =>
    s.type === "open" && s.view === "work.projects" ? [s.sub] : [],
  );
  for (const sub of asked) act(() => fake.view(sub, body));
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
  projects(fake, "lark", ...others.map(([name]) => name));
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

/** What the dialog says of the presets while it reads them. */
const presetsWait = () =>
  document.querySelector('.start-agent-presets ~ .start-agent-hint[role="status"]')?.textContent;

/** What the dialog says its start waits on. */
const waitsOn = () => document.querySelector('.start-agent-wait[role="status"]')?.textContent;

/** What the form says of the folder it starts in. */
const startsWhere = () => document.querySelector(".start-agent-where")?.textContent;

/** Chooses the project whose row starts with `name`. */
const choose = (name: string) => chooseOf("Project", name);

const presets = () => [...document.querySelectorAll<HTMLInputElement>(".start-agent-preset input")];
const preset = () => presets().find((input) => input.checked)?.value;
const chosenTitle = () =>
  presets()
    .find((input) => input.checked)
    ?.parentElement?.querySelector(".start-agent-preset-title")?.textContent;
const pickPreset = (key: string) =>
  act(() =>
    presets()
      .find((input) => input.value === key)
      ?.click(),
  );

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

const recent = () =>
  [...document.querySelectorAll('[role="group"] button')].map((b) => b.textContent);

/** Lets what the form asked as it opened land. */
const settled = () => act(async () => new Promise((resolve) => setTimeout(resolve, 0)));

/** Draws the page with `launchers` named in the file. */
const openWith = (launchers: readonly object[], reply: () => unknown = () => STARTED) =>
  open(reply, pastOf, undefined, () => ({ launchers, problem: null }));

/** What is said under Start with, a line each. */
const launcherWords = () => {
  const by = button("Start with: ")?.getAttribute("aria-describedby");
  const said = document.getElementById(by ?? "");
  return [...(said?.querySelectorAll("p") ?? [])].map((line) => line.textContent);
};

/** Each choice of what to start with, what is said beside it, and whether it can be picked. */
const harnessChoices = async () => {
  await openSelect("Start with");
  return choices().map((row, at) => {
    const [name, note = ""] = choiceWords()[at] ?? [];
    return [name, note, row.getAttribute("aria-disabled") !== "true"];
  });
};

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
const pickModel = (name: string) => chooseOf("Model", name);
/** The models offered, whose list it closes again on Default. */
const modelsOffered = async () => {
  await openSelect("Model");
  const names = choiceWords().map(([name]) => name);
  await pressChoice(choices()[0]);
  return names;
};
/** Picks what the row that begins with `name` starts. */
const pickHarness = (name: string) => chooseOf("Start with", name);

const chooseWorker = () =>
  act(() => document.querySelector<HTMLElement>('input[value="worker"]')?.click());

const EFFORTS = [
  { id: "opus", name: "Opus", description: null, efforts: ["low", "high", "max"] },
  { id: "sonnet", name: "Sonnet", description: null, efforts: ["low", "high"] },
  { id: "haiku", name: "Haiku", description: null },
];
const pickEffort = (name: string) => chooseOf("Effort", name);

/** Draws the page where the models take efforts, and config.toml names `own` for Claude Code. */
const openEfforts = (reply: () => unknown = () => STARTED, own?: object) =>
  open(
    reply,
    () => ({ sessions: [PAST], models: EFFORTS }),
    undefined,
    () => ({
      launchers: [listedLauncher()],
      harnesses: own === undefined ? [] : [{ harness: "claude-code", models: [], ...own }],
      problem: null,
    }),
  );

describe("reading what presets say from the start form", () => {
  it("goes to every preset's text for Standard and Minimal, and to the chosen one's for any other", async () => {
    open(noAnswer);
    const chosen = [chosenTitle()];
    await press("Read what presets say");
    await press("Back to it");
    pickPreset("/minimal");
    chosen.push(chosenTitle());
    await press("Read what presets say");
    await press("Back to it");
    chooseWorker();
    await press("Read what this preset says");
    expect([chosen, read]).toEqual([
      ["Standard", "Minimal"],
      [undefined, undefined, "worker"],
    ]);
  });

  it("keeps what is filled in while it is away, and gives focus back to the way there", async () => {
    open(noAnswer);
    await act(() => new Promise((resolve) => setTimeout(resolve, 0)));
    chooseWorker();
    type("Name", "docs-2");
    await press("Read what this preset says");
    const away = dialogs();
    await press("Back to it");
    expect([
      away,
      field("Name")?.value,
      document.querySelector<HTMLInputElement>('input[value="worker"]')?.checked,
      document.activeElement?.textContent,
    ]).toEqual([0, "docs-2", true, "Read what this preset says"]);
  });
});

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
    await pickHarness("Codex");
    await press("Start");
    expect(launches().map((l) => l.body)).toEqual([
      { harness: "codex", cwd: "~/src/lark", project: { none: true } },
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
    ]).toEqual([0, expect.stringContaining("Started agent @wren."), `/agents/${ID}`]);
  });

  it("starts an agent by the name typed after an @", async () => {
    const { launches } = open(() => STARTED);
    type("Directory", "~/src/lark");
    type("Name", "@wren");
    await press("Start");
    expect([launches().map((l) => l.body), document.querySelector(".toast")?.textContent]).toEqual([
      [expect.objectContaining({ name: "wren" })],
      expect.stringContaining("Started agent @wren."),
    ]);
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
      expect.stringContaining("Started agent @lark-4."),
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

  it("brings why the start as a whole was refused into view, each time", async () => {
    const shown: (string | null)[] = [];
    vi.spyOn(Element.prototype, "scrollIntoView").mockImplementation(function (this: Element) {
      shown.push(this.textContent);
    });
    open(() => refused("launch_failed", "claude isn't installed"));
    type("Directory", "~/src/lark");
    await press("Start");
    await press("Start");
    expect(shown).toEqual(["claude isn't installed", "claude isn't installed"]);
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
    await pickHarness("Codex");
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
    const { fake } = open(() => new Promise(() => undefined));
    oneStarts(fake, "installing", [["fern", [2]]]);
    await choose("fern");
    await pickHarness("Codex");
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

  it("asks once for the default name of an agent in no project", async () => {
    vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
    // Every path it asks, as only the default name's answer is read as one.
    const { fake } = open(
      () => STARTED,
      () => ({ name: "lark-1", project: "" }),
    );
    type("Directory", "~/src/lark");
    // Its answer draws the form again, which asks no more.
    for (let n = 0; n < 4; n++) await act(() => vi.advanceTimersByTimeAsync(300));
    const asked = fake.sent
      .filter((s) => s.type === "act")
      .filter((s) => s.path === "/v1/agents/default-name");
    expect(asked.map((s) => s.body)).toEqual([{ cwd: "~/src/lark", project: { none: true } }]);
  });

  it("starts in the project chosen, in its folder though its agents are in others", async () => {
    const { fake, launches } = open(() => STARTED);
    fleet(fake, [["lark", [1, 2]]]);
    await choose("lark");
    const where = document.querySelector(".start-agent-where p")?.textContent;
    await press("Start");
    expect([where, launches().map((l) => [l.path, l.body])]).toEqual([
      "Starts in /made/lark",
      [["/v1/agents", { harness: "claude-code", cwd: "/made/lark", project: "lark" }]],
    ]);
  });

  it("lets the person start in another folder than the project's", async () => {
    const { fake, launches } = open(() => STARTED);
    fleet(fake, [["lark", [1]]]);
    await choose("lark");
    await press("Change");
    const given = [field("Directory")?.value, document.activeElement === field("Directory")];
    expect(field("Directory")).toBeDefined();
    type("Directory", "/src/other");
    await press("Start");
    expect([given, launches().map((l) => l.body)]).toEqual([
      ["/made/lark", true],
      [expect.objectContaining({ cwd: "/src/other", project: "lark" })],
    ]);
  });

  it("says a start in a role was refused of the start, not of Directory", async () => {
    open(() => refused("invalid_request", "no preset is defined as worker"));
    await settled();
    pickPreset("worker");
    type("Directory", "~/src/lark");
    await press("Start");
    expect([alerts(), wrong("Directory")]).toEqual([
      ["no preset is defined as worker"],
      ["false", null],
    ]);
  });

  it("starts an agent of no project in any role picked", async () => {
    const { launches } = open(() => STARTED);
    await settled();
    pickPreset("lead");
    type("Directory", "~/src/lark");
    await press("Start");
    expect(launches().map((l) => [l.path, l.body])).toEqual([
      [
        "/v1/presets/lead/agents",
        { harness: "claude-code", cwd: "~/src/lark", project: { none: true } },
      ],
    ]);
  });

  it("draws the icon and color a role's file gives it, whichever role that is, and none for no preset", async () => {
    const marked = { icon: "flask", color: "cyan" } as const;
    open(
      () => STARTED,
      noAnswer,
      () => presetsAnswer([presetDefinition("lead"), presetDefinition("worker", marked)]),
    );
    await settled();
    const icons = presets().map((input) => {
      const icon = input.parentElement?.querySelector<HTMLElement>(".preset-icon");
      return [input.value, icon?.dataset["color"]];
    });
    expect(icons).toEqual([
      ["", undefined],
      ["/minimal", undefined],
      ["lead", undefined],
      ["worker", "cyan"],
    ]);
  });

  it("opens with Standard in a project as in No project, and keeps the preset picked", async () => {
    const { fake } = open(() => STARTED);
    await settled();
    fleet(fake, [["lark", [1]]]);
    const seen = [chosenTitle()];
    await choose("lark");
    seen.push(chosenTitle());
    pickPreset("worker");
    await choose("No project");
    seen.push(chosenTitle());
    expect(seen).toEqual(["Standard", "Standard", "Worker"]);
  });

  it("asks for no instructions for Minimal alone, not for Standard, in a project too", async () => {
    const { fake, launches } = open(() => refused("unavailable", "busy"));
    fleet(fake, [["lark", [1, 2]]]);
    await choose("lark");
    await press("Start");
    pickPreset("/minimal");
    await press("Start");
    const standard = { harness: "claude-code", cwd: "/made/lark", project: "lark" };
    expect(launches().map((l) => [l.path, l.body])).toEqual([
      ["/v1/agents", standard],
      ["/v1/agents", { ...standard, instructions: "none" }],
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
    pickPreset("worker");
    await press("Start");
    expect([offered, said, launches().map((l) => [l.path, l.body])]).toEqual([
      ["Default", "Ask first", "Accept edits", "Auto", "Plan only"],
      expect.stringContaining("Standard · permissions: Plan only"),
      [
        ["/v1/agents", expect.objectContaining({ permissionMode: "plan" })],
        ["/v1/presets/worker/agents", expect.objectContaining({ permissionMode: "plan" })],
      ],
    ]);
  });

  it("keeps the permissions picked for another harness that offers them", async () => {
    const { launches } = open(() => STARTED);
    type("Directory", "~/src/lark");
    await press("More");
    pickMode("Ask first");
    await press("Fewer options");
    await pickHarness("Codex");
    const said = [summary(), notice()];
    await press("Start");
    expect([said, launches().map((l) => l.body)]).toEqual([
      [expect.stringContaining("Codex · Standard · permissions: Ask ·"), ""],
      [expect.objectContaining({ harness: "codex", permissionMode: "ask" })],
    ]);
  });

  it("says that a harness lacks the permissions picked, and starts in its default", async () => {
    const { launches } = open(() => STARTED);
    type("Directory", "~/src/lark");
    await press("More");
    pickMode("Plan only");
    await press("Fewer options");
    await pickHarness("Codex");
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
    await pickHarness("Codex");
    await pickHarness("Claude Code");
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
    await pickModel("Opus");
    await press("Fewer options");
    const said = summary();
    await press("Start");
    pickPreset("worker");
    await press("More");
    const shown = selectButton("Model")?.textContent;
    await press("Start");
    expect([said, shown, launches().map((l) => [l.path, l.body])]).toEqual([
      expect.stringContaining("Standard · model: Opus ·"),
      "Model: Opus",
      [
        ["/v1/agents", expect.objectContaining({ model: "opus" })],
        ["/v1/presets/worker/agents", expect.objectContaining({ model: "opus" })],
      ],
    ]);
    expect(modelReads(fake)).toBe(1);
  });

  it("asks for the models again once a list has failed, when asked to", async () => {
    const lists = [refused("unavailable", "it exited with 1"), { models: MODELS }];
    open(() => STARTED, failingFirst(lists));
    await press("More");
    const before = await modelsOffered();
    await press("Ask for its models again");
    const isThere = document.activeElement === selectButton("Model");
    expect([before, isThere, await modelsOffered()]).toEqual([
      ["Default"],
      true,
      ["Default", "Opus"],
    ]);
  });

  it("gives a start on another model a key of its own", async () => {
    const { launches } = open(() => refused(null, "couldn't reach the daemon"), pastOf);
    type("Directory", "~/src/lark");
    await press("More");
    await press("Start");
    await pickModel("Opus");
    await press("Start");
    expect(new Set(launches().map((l) => l.key)).size).toBe(2);
  });

  it("starts an agent through the launcher picked, on a model of the launcher's own", async () => {
    const { launches } = openWith([listedLauncher()]);
    await settled();
    type("Directory", "~/src/lark");
    await press("More");
    await pickHarness("claude-gateway");
    await pickModel("some-model");
    const said = summary();
    await press("Start");
    expect([said, launches().map((l) => l.body)]).toEqual([
      expect.stringContaining("claude-gateway · Standard · model: some-model"),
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
      await pickHarness("claude-gateway");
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
    await pickHarness("Codex");
    await press("Start");
    expect(waitsOn()).toBe("");
  });

  it("says what a launcher runs, and that it has changed since its person last started it", async () => {
    const said = [];
    for (const started of ["no", "changed", "yes"] as const) {
      openWith([listedLauncher({ started })]);
      await settled();
      const before = launcherWords();
      await pickHarness("claude-gateway");
      said.push([...before, ...launcherWords()]);
      unmount();
    }
    const runs = "Claude Code, started with wrapper claude.";
    expect(said).toEqual([
      ["", runs],
      ["", `${runs} The launcher has changed since you last started it.`],
      ["", runs],
    ]);
  });

  it("offers a launcher that can't be used greyed, with why, and says nothing without launchers", async () => {
    const said = [];
    const why = "old-wrapper isn't on the PATH agents start with";
    for (const launchers of [[listedLauncher({ name: "old", problem: why })], []]) {
      openWith(launchers);
      await settled();
      said.push([await harnessChoices(), launcherWords()]);
      unmount();
    }
    const alone = [
      ["Claude Code", "", true],
      ["Codex", "", true],
      ["opencode", "", true],
    ];
    expect(said).toEqual([
      [[...alone, ["old", `Can't be used: ${why}.`, false]], [""]],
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
    await pickHarness("claude-gateway");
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
    await pickHarness("claude-gateway");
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
    await pickHarness("claude-gateway");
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
    await pickHarness("claude-gateway");
    await press("Start");
    expect([wrong("Directory"), alerts()]).toEqual([["false", null], [why]]);
  });

  it("doesn't say that a launcher waits on its harness's install, which it doesn't use", async () => {
    const { fake } = openWith([listedLauncher()], never);
    await settled();
    oneStarts(fake, "installing", [], "claude-code");
    type("Directory", "~/src/lark");
    await pickHarness("claude-gateway");
    await press("Start");
    expect(notice()).toBe("");
  });

  it("says that a launcher lacks the model picked, and starts on the launcher's default", async () => {
    openWith([listedLauncher()]);
    await settled();
    await press("More");
    await pickModel("Opus");
    await pickHarness("claude-gateway");
    const dropped = notice();
    await pickModel("some-model");
    await pickHarness("Claude Code");
    expect([dropped, notice()]).toEqual([
      "Opus is Claude Code's, so the model is Default.",
      "some-model is claude-gateway's, so the model is Default.",
    ]);
  });

  it("says that another harness lacks the model picked, and starts on its default", async () => {
    const { launches } = open(() => STARTED, pastOf);
    type("Directory", "~/src/lark");
    await press("More");
    await pickModel("Opus");
    await pickHarness("Codex");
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
    await pickModel("Opus");
    await pickHarness("Codex");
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
    await pickModel("Opus (opus-1m)");
    await pickHarness("Codex");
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
      "wren · Claude Code · Standard · ~/src/lark",
      expect.stringContaining("The last one: Older"),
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
    await pickHarness("Codex");
    seen.push(summary());
    await pickHarness("Claude Code");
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
    await settled();
    const said = [alerts(), presets().length];
    type("Directory", "~/src/lark");
    await press("Start");
    expect([...said, launches().map((l) => l.path)]).toEqual([
      [expect.stringContaining("no config folder")],
      2,
      ["/v1/agents"],
    ]);
  });

  it("starts an agent of none at once while it is still reading the roles, and says it is", async () => {
    const { launches } = open(
      () => STARTED,
      noAnswer,
      () => new Promise(() => undefined),
    );
    await settled();
    const said = presetsWait();
    type("Directory", "~/src/lark");
    await press("Start");
    expect([said, launches().map((l) => l.path)]).toEqual(["Reading the presets…", ["/v1/agents"]]);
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
    await settled();
    answer = late.promise;
    const failed = [alerts(), presetsWait()];
    await press("Read the presets again");
    const again = [alerts(), presetsWait(), button("Read the presets again")];
    const focused = document.activeElement?.closest(".start-agent-preset")?.textContent;
    await act(async () => late.resolve(PRESETS));
    expect([failed, again, focused, presets().map(({ value }) => value), presetsWait()]).toEqual([
      [["Couldn't read the presets: Bazhen is too busy to answer right now."], undefined],
      [[], "Reading the presets…", undefined],
      expect.stringContaining("Standard"),
      ["", "/minimal", "lead", "worker"],
      undefined,
    ]);
  });

  it("stops each read but the page's of the roles as it closes", async () => {
    const { fake } = open(() => STARTED, never, never);
    await press("More");
    const before = stopped(fake);
    await press("Cancel");
    expect([before, stopped(fake)]).toEqual([
      ["/v1/presets"],
      ["/v1/launchers", "/v1/presets", "/v1/harnesses/claude-code/models"],
    ]);
  });

  it("keeps the role picked while the roles were being read, once they are", async () => {
    const late = Promise.withResolvers<unknown>();
    const { fake } = open(
      () => STARTED,
      noAnswer,
      () => late.promise,
    );
    fleet(fake, [["lark", [1]]]);
    await choose("lark");
    const before = preset();
    pickPreset("");
    await act(async () => late.resolve(PRESETS));
    expect([before, presets().length, preset()]).toEqual(["", 4, ""]);
  });

  it("starts an agent at the room the page last gave a terminal, a try again under its key", async () => {
    const replies = [() => refused(null, "no answer"), () => STARTED];
    const { launches, streams } = open(() => replies.shift()?.());
    await settled();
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

  it("can start in a project while the presets are still being read", async () => {
    const { fake } = open(() => STARTED, noAnswer, never);
    fleet(fake, [["lark", [1]]]);
    await choose("lark");
    expect(button("Start")?.disabled).toBe(false);
  });

  it("opens on a project just made, before the daemon lists it", async () => {
    const { fake } = open(() => STARTED);
    fleet(fake, []);
    await press("Cancel");
    await press("Just made");
    await press("Beside");
    expect(document.querySelector(".start-agent-where")?.textContent).toContain(
      "Starts in /willow",
    );
  });

  it("opens on the project it is given, with No project still to choose", async () => {
    const { fake, launches } = open(() => STARTED);
    fleet(fake, [["lark", [1]]]);
    await press("Cancel");
    await press("Beside");
    const opened = button("Project: ")?.textContent;
    await press("Start");
    await press("Beside");
    await choose("No project");
    expect([opened, launches().map((l) => l.body), button("Project: ")?.textContent]).toEqual([
      "Project: lark",
      [{ harness: "claude-code", cwd: "/made/lark", project: "lark" }].map((body) =>
        expect.objectContaining(body),
      ),
      "Project: No project",
    ]);
  });

  it("asks for the project first, its list open, and can't start until one is chosen", async () => {
    const { fake, launches } = open(() => STARTED);
    fleet(fake, [["lark", [1]]]);
    await press("Cancel");
    await press("Asking");
    const asked = [
      button("Project: ")?.textContent,
      choices().length,
      button("Start")?.disabled,
      field("Directory"),
      summary()?.includes("no project yet"),
    ];
    await act(async () => choices()[0]?.click());
    const chosen = [button("Project: ")?.textContent, choices().length, startsWhere()];
    await press("Start");
    expect([asked, chosen, launches().map((l) => l.body)]).toEqual([
      ["Project: Choose a project", 2, true, undefined, true],
      ["Project: lark", 0, expect.stringContaining("Starts in /made/lark")],
      [expect.objectContaining({ cwd: "/made/lark", project: "lark" })],
    ]);
  });

  it("asks for a directory once No project is the one chosen", async () => {
    const { fake } = open(() => STARTED);
    fleet(fake, [["lark", [1]]]);
    await press("Cancel");
    await press("Asking");
    const unasked = field("Directory");
    await act(async () => choices()[1]?.click());
    const before = button("Start")?.disabled;
    type("Directory", "~/src/lark");
    const after = button("Start")?.disabled;
    expect([unasked, button("Project: ")?.textContent, before, after]).toEqual([
      undefined,
      "Project: No project",
      true,
      false,
    ]);
  });

  it("lists every project and No project in the person's order, whatever other names agents have", async () => {
    const { fake } = open(() => STARTED);
    fleet(fake, [["birch", [1]]]);
    projects(fake, "lark", "fern");
    await press("Project: ");
    expect(choices().map((row) => row.textContent.trim())).toEqual([
      "lark No agents running",
      "fern No agents running",
      "No project Pick a directory",
    ]);
  });

  it("starts in no project where the projects can't be read, and says why", async () => {
    const { fake, launches } = open(() => STARTED);
    failProjects(fake);
    const said = alerts();
    type("Directory", "~/src/lark");
    await press("Start");
    expect([said, launches().map((l) => l.body)]).toEqual([
      [expect.stringMatching(/^Couldn't read your projects: /)],
      [expect.objectContaining({ cwd: "~/src/lark", project: { none: true } })],
    ]);
  });

  it("asks nothing when Start is pressed with fields wrong, and goes to the first of them", async () => {
    vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"], shouldAdvanceTime: true });
    const { launches } = open(() => STARTED, wrongFolder);
    await settle();
    type("Directory", "/lark");
    type("Name", "two words");
    void leave("Directory");
    await settle();
    await press("Start");
    expect([alerts().length, field("Directory") === document.activeElement, launches()]).toEqual([
      2,
      true,
      [],
    ]);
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

  it("says at once that a project's folder has gone", async () => {
    vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"], shouldAdvanceTime: true });
    const { fake } = open(() => STARTED, wrongFolder);
    fleet(fake, [["lark", []]]);
    await choose("lark");
    await settle();
    expect(alerts()).toEqual(["/lark does not exist"]);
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

describe("the effort in the start form", () => {
  it("starts at the effort picked, folded or not, and says it by Start", async () => {
    const { launches } = openEfforts();
    type("Directory", "~/src/lark");
    await press("More");
    await pickModel("Opus");
    await pickEffort("max");
    await press("Fewer options");
    const said = summary();
    await press("Start");
    expect([said, launches().map((l) => l.body)]).toEqual([
      expect.stringContaining("Standard · model: Opus · effort: max ·"),
      [expect.objectContaining({ model: "opus", effort: "max" })],
    ]);
  });

  it("names no effort where none is picked", async () => {
    const { launches } = openEfforts();
    type("Directory", "~/src/lark");
    await press("More");
    const shown = selectButton("Effort")?.textContent;
    await press("Start");
    expect([shown, launches().map((l) => "effort" in l.body)]).toEqual([
      "Effort: Default",
      [false],
    ]);
  });

  it("drops an effort the model picked next lacks, says so, and has it again on one with it", async () => {
    const { launches } = openEfforts(() => refused("unavailable", "busy"));
    type("Directory", "~/src/lark");
    await press("More");
    await pickModel("Opus");
    await pickEffort("max");
    const said = [];
    for (const model of ["Sonnet", "Haiku", "Default", "Opus"]) {
      await pickModel(model);
      said.push([selectButton("Effort")?.textContent, notice()]);
      await press("Start");
    }
    expect([said, launches().map((l) => Reflect.get(l.body, "effort"))]).toEqual([
      [
        ["Effort: Default", "Sonnet has no effort “max”, so the effort is Default."],
        [undefined, "Haiku takes no effort, so “max” isn't used."],
        [
          "Effort: Default",
          "Not every model of Claude Code has the effort “max”, so the effort is Default.",
        ],
        ["Effort: max", ""],
      ],
      [undefined, undefined, undefined, "max"],
    ]);
  });

  it("keeps an effort for what it was picked for, and says so of a harness and of a launcher", async () => {
    const { launches } = openEfforts();
    await settled();
    type("Directory", "~/src/lark");
    await press("More");
    await pickEffort("high");
    await pickHarness("Codex");
    const said = [selectButton("Effort")?.textContent, notice()];
    await pickHarness("claude-gateway");
    said.push(selectButton("Effort")?.textContent, notice());
    await press("Start");
    expect([said, launches().map((l) => "effort" in l.body)]).toEqual([
      [
        "Effort: Default",
        "“high” is Claude Code's, so the effort is Default.",
        undefined,
        "“high” is Claude Code's, so the effort is Default.",
      ],
      [false],
    ]);
  });

  it("says a refusal of the start as a whole where it may be of the effort, picked or config.toml's", async () => {
    const why = "claude-code's opus has no effort high: it takes low";
    const said = [];
    for (const [own, picked] of [
      [undefined, "high"],
      [{ effort: "high" }, "Default"],
    ] as const) {
      openEfforts(() => refused("invalid_request", why), own);
      await settled();
      type("Directory", "~/src/lark");
      await press("More");
      await pickEffort(picked);
      await press("Start");
      said.push([wrong("Directory"), alerts()]);
      unmount();
    }
    expect(said).toEqual([
      [["false", null], [why]],
      [["false", null], [why]],
    ]);
  });

  it("says once started that config.toml's effort wasn't checked, where the answer says so", async () => {
    const said = [];
    for (const answer of [STARTED, { ...STARTED, effort: "high", effortUnchecked: true }]) {
      openEfforts(() => answer, { effort: "high" });
      type("Directory", "~/src/lark");
      type("Name", "wren");
      await press("Start");
      said.push(document.querySelector(".toast")?.textContent.includes("wasn't checked"));
      unmount();
    }
    expect(said).toEqual([false, true]);
  });
});
