// @vitest-environment happy-dom
import type { LauncherConnection, ListedLauncher, RemoteSession } from "@bazhen/protocol/web";
import { act, createElement, useState } from "react";
import { afterEach, describe, expect, it } from "vitest";
import { ProjectsProvider } from "../../shell/project.tsx";
import { projectsBody, rowsBody } from "../../shell/projects.fixture.ts";
import { StreamsContext } from "../../terminal/streams.ts";
import { fakeStreams } from "../../terminal/terminal.fixture.ts";
import { listedLauncher, wireId } from "../agent/agent.fixture.ts";
import { mounted } from "../needs-you/needs.fixture.ts";
import { choiceWords, choose, saidUnder, selectButton } from "../select.fixture.ts";
import { StartAgent } from "./StartAgent.tsx";

const { mount, unmount } = mounted();
afterEach(unmount);

const DIGEST = "0a".repeat(32);
const devbox = (more: Partial<ListedLauncher> = {}) =>
  listedLauncher({
    name: "devbox",
    harness: "opencode",
    command: ["devbox-where"],
    connect: ["devbox-up", "--wait"],
    models: [],
    model: "maker/big",
    remote: true,
    started: "yes",
    digest: DIGEST,
    ...more,
  });

const session = (id: string, title: string, more: Partial<RemoteSession> = {}): RemoteSession => ({
  id,
  title,
  folder: "/work/app",
  updatedAt: "2026-12-27T10:00:00Z",
  working: false,
  heldBy: null,
  ...more,
});

const SESSIONS = [
  session("ses_1", "Tidy the export", { heldBy: wireId("agent", 1) }),
  session("ses_2", "Fix the login", { working: true }),
  session("ses_3", ""),
];
const THERE = { box: null, sessions: SESSIONS, repositories: ["/work/app", "/work/api"] };
const MODELS = {
  models: [
    { id: "maker/big", name: "maker/big", description: null, efforts: ["low", "high"] },
    { id: "maker/small", name: "maker/small", description: null },
  ],
};

const refusal = (code: string, message: string) =>
  Promise.reject(Object.assign(new Error(message), { problem: { code, message } }));

/** Longer than what is typed is left to stand before it is asked for. */
const SETTLED_MS = 350;
const settled = (ms = 0) => act(async () => new Promise((resolve) => setTimeout(resolve, ms)));

/** The dialog, which closes once it has started an agent or led to one. */
function Form({ asksProject }: { asksProject: boolean }) {
  const [isOpen, onOpenChange] = useState(true);
  return createElement(StartAgent, {
    isOpen,
    onOpenChange,
    asksProject,
    isAside: false,
    onRead: () => undefined,
    onStarted: (go) => {
      onOpenChange(false);
      go();
    },
  });
}

/** Answers for the other computer: `sessions` by the path they are asked with. */
const answering = (sessions: (path: string) => unknown) => (path: string) =>
  path.includes("/models?") ? MODELS : sessions(path);

/** Answers each ask for the models there with the next of `models`. */
const modelsInTurn = (models: (() => unknown)[]) => (path: string) =>
  path.includes("/models?") ? models.shift()?.() : THERE;

/** Finds a session by its title that is too old for the list. */
const searched = (path: string) =>
  path.includes("search=") ? { ...THERE, sessions: [session("ses_9", "An old login")] } : THERE;

const ASLEEP = () => refusal("not_connected", "devbox isn't connected. Its command said: asleep");

/** Longer than between two asks how far the connecting is. */
const PACED_MS = 1100;

/**
 * A computer whose way is closed until connecting it, which stands as each of `stands` says in
 * turn, has come to an end. `found` is how it stands as the form opens.
 */
function wayThere(stands: LauncherConnection[], found: LauncherConnection = { state: "none" }) {
  let now = found;
  let begun = found.state !== "none";
  return (path: string) => {
    if (path.endsWith("/connect")) {
      if (begun) now = stands.shift() ?? now;
      begun = true;
      return now;
    }
    if (now.state !== "connected") return ASLEEP();
    return path.includes("/models?") ? MODELS : THERE;
  };
}

/** A computer whose way is lost once its sessions were listed. */
function thereOnce() {
  const lists = [THERE];
  return answering(() => lists.shift() ?? ASLEEP());
}

/** What the form says of the way there. */
const wayWords = (line = 0) =>
  document.querySelectorAll(".connect-launcher > p").item(line)?.textContent;

/** Draws the form with `launcher` picked. What it asks of the other computer `there` answers. */
async function pick({
  launcher = devbox(),
  there = answering(() => THERE),
  launch = (): unknown => ({ agentId: wireId("agent", 4), terminalId: null, eventIds: [] }),
  asksProject = false,
} = {}) {
  window.history.replaceState(null, "", "/needs-you");
  const { fake, render } = mount((path) => {
    if (path === "/v1/launchers") return { launchers: [launcher], problem: null };
    if (path.startsWith("/v1/launchers/")) return there(path);
    if (path === "/v1/presets") return { presets: [] };
    return path === "/v1/agents" ? launch() : refusal("unavailable", "");
  }, null);
  const page = createElement(ProjectsProvider, null, createElement(Form, { asksProject }));
  render(createElement(StreamsContext, { value: fakeStreams({ screen: "" }) }, page));
  for (const sent of fake.sent) {
    if (sent.type !== "open") continue;
    if (sent.view === "work.projects") act(() => fake.view(sent.sub, rowsBody([[1, "lark"]])));
    if (sent.view === "agents") act(() => fake.view(sent.sub, projectsBody([["lark", [1]]])));
  }
  await settled();
  await choose("Start with", "devbox");
  const asked = () =>
    fake.sent.flatMap((s) =>
      s.type === "get" && s.path.startsWith("/v1/launchers/") ? [s.path] : [],
    );
  const launched = () =>
    fake.sent.flatMap((s) => (s.type === "act" && s.path === "/v1/agents" ? [s.body] : []));
  const posted = () =>
    fake.sent.flatMap((s) => (s.type === "act" && s.path.endsWith("/connect") ? [s.body] : []));
  const readLaunchers = () =>
    fake.sent.filter((s) => s.type === "get" && s.path === "/v1/launchers").length;
  return { asked, launched, posted, readLaunchers };
}

const button = (label: string) => {
  const all = [...document.querySelectorAll<HTMLButtonElement>("button")];
  return (
    all.find((b) => b.textContent === label) ?? all.find((b) => b.textContent.startsWith(label))
  );
};
async function press(label: string) {
  act(() => button(label)?.click());
  await settled();
}

/** Whether Start can't be pressed, and whether the form says that it wants a project. */
const waitsForProject = () => [
  button("Start")?.disabled,
  document.querySelector(".start-agent-summary")?.textContent.includes("no project yet"),
];

const labelled = (label: string) =>
  [...document.querySelectorAll("label")].find((l) => l.textContent.startsWith(label))?.control;
const searchBox = () => document.querySelector<HTMLInputElement>('input[type="search"]');

/** Gives `field` the value `text`, as React hears it. */
const give = (field: HTMLElement | null | undefined, text: string) =>
  act(() => {
    Reflect.set(HTMLInputElement.prototype, "value", text, field);
    field?.dispatchEvent(new Event("input", { bubbles: true }));
  });

const toExisting = async () => {
  const tabs = [...document.querySelectorAll<HTMLElement>("[role=tab]")];
  act(() => tabs.find((tab) => tab.textContent === "Existing session")?.click());
  await settled();
};
const rows = () => [
  ...document.querySelectorAll<HTMLButtonElement>(".start-agent-sessions li > button"),
];
const titles = () => rows().map((row) => row.firstElementChild?.textContent);
const alerts = () => [...document.querySelectorAll('[role="alert"]')].map((e) => e.textContent);
const query = (path: string | undefined) => {
  const url = new URL(path ?? "", "http://bazhen");
  return [url.pathname, Object.fromEntries(url.searchParams)];
};

const COMMON = {
  harness: "opencode",
  launcher: "devbox",
  launcherDigest: DIGEST,
  cwd: "~",
  project: { none: true },
};

describe("RemoteFields", () => {
  it("runs nothing of a launcher not started yet before Look, having shown its command", async () => {
    const { asked } = await pick({ launcher: devbox({ started: "no" }) });
    const words = document.querySelector(".start-agent-connect p")?.textContent;
    const before = [asked().length, button("Start")?.disabled];
    await press("Look");
    expect([words, before, query(asked()[0])]).toEqual([
      "Look runs devbox-where. Connect, when you press it, runs devbox-up --wait. Both are from your config.toml. Look only finds the opencode server on another computer, and starts nothing there.",
      [0, true],
      ["/v1/launchers/devbox/sessions", { digest: DIGEST }],
    ]);
  });

  it("starts a new session in the newest one's repository, with nothing of a start here", async () => {
    const { asked, launched } = await pick();
    await settled(SETTLED_MS);
    const fields = [
      ...document.querySelectorAll(".start-agent-group :is(.start-agent-label, .select-label)"),
    ];
    const labels = fields.map((e) => e.textContent).filter((label) => label !== "Start with");
    await press("Start");
    expect([labels, query(asked()[1]), launched()]).toEqual([
      ["Repository on devbox", "Model", "Effort", "Name"],
      ["/v1/launchers/devbox/models", { folder: "/work/app", digest: DIGEST }],
      [expect.objectContaining({ ...COMMON, remote: { folder: "/work/app" } })],
    ]);
    expect(launched()[0]).not.toHaveProperty("instructions");
  });

  it("waits for the project where the form asks for one, and starts in it there", async () => {
    const { launched } = await pick({ asksProject: true });
    const before = waitsForProject();
    await choose("Project", "lark");
    const after = waitsForProject();
    await press("Start");
    expect([before, after, launched()]).toEqual([
      [true, true],
      [false, false],
      [expect.objectContaining({ project: "lark", remote: { folder: "/work/app" } })],
    ]);
  });

  it("starts in no project with no word of a directory here", async () => {
    const { launched } = await pick({ asksProject: true });
    const offered = choiceWords().at(-1);
    await choose("Project", "No project");
    const waits = waitsForProject();
    const directory = labelled("Directory");
    await press("Start");
    expect([offered, waits, directory, launched()]).toEqual([
      ["No project"],
      [false, false],
      undefined,
      [expect.objectContaining({ ...COMMON, remote: { folder: "/work/app" } })],
    ]);
  });

  it("starts on the folder, the model and the effort picked", async () => {
    const { launched } = await pick();
    await press("/work/api");
    await settled(SETTLED_MS);
    await choose("Model", "maker/small");
    const without = selectButton("Effort");
    await choose("Model", "maker/big");
    await choose("Effort", "high");
    await press("Start");
    expect([without, launched()]).toEqual([
      undefined,
      [
        expect.objectContaining({
          remote: { folder: "/work/api" },
          model: "maker/big",
          effort: "high",
        }),
      ],
    ]);
  });

  it("drops an effort the model picked next lacks, says so, and has it again on one with it", async () => {
    const { launched } = await pick();
    await settled(SETTLED_MS);
    await choose("Model", "maker/big");
    await choose("Effort", "high");
    await choose("Model", "maker/small");
    const said = document.querySelector(".start-agent-wait")?.textContent;
    await choose("Model", "maker/big");
    const back = [
      selectButton("Effort")?.textContent,
      document.querySelector(".start-agent-wait")?.textContent,
    ];
    await press("Start");
    expect([said, back, launched()]).toEqual([
      "maker/small takes no effort, so “high” isn't used.",
      ["Effort: high", ""],
      [expect.objectContaining({ model: "maker/big", effort: "high" })],
    ]);
  });

  it("keeps the effort picked while another folder's models are read, or can't be, and starts at it", async () => {
    const got = [];
    for (const late of [
      () => new Promise(() => undefined),
      () => refusal("unavailable", "too slow"),
    ]) {
      const models = [() => MODELS, late];
      const { launched } = await pick({ there: modelsInTurn(models) });
      await settled(SETTLED_MS);
      await choose("Model", "maker/big");
      await choose("Effort", "high");
      await press("/work/api");
      await settled(SETTLED_MS);
      const shown = selectButton("Effort")?.textContent;
      await press("Start");
      got.push([shown, launched()]);
      unmount();
    }
    const start = { remote: { folder: "/work/api" }, model: "maker/big", effort: "high" };
    expect(got).toEqual([
      ["Effort: high", [expect.objectContaining(start)]],
      ["Effort: high", [expect.objectContaining(start)]],
    ]);
  });

  it("speaks of the launcher's effort until another effort or another model is picked", async () => {
    await pick({ launcher: devbox({ effort: "high" }) });
    await settled(SETTLED_MS);
    const byDefault = saidUnder("Model");
    await choose("Effort", "low");
    const atLow = saidUnder("Model");
    await choose("Model", "maker/small");
    expect([byDefault, atLow, saidUnder("Model")]).toEqual([
      "Default is maker/big at high effort, as config.toml says for devbox.",
      "Default is maker/big, as config.toml says for devbox.",
      "",
    ]);
  });

  it("asks for the whole path of a folder, and starts on no other", async () => {
    const { launched } = await pick();
    give(labelled("Repository"), "app");
    await press("Start");
    expect([alerts(), launched()]).toEqual([["Give the whole path there, from / on."], []]);
  });

  it("opens the session picked, whatever was picked for a new one", async () => {
    const { launched } = await pick();
    await settled(SETTLED_MS);
    await choose("Model", "maker/small");
    await toExisting();
    const said = rows().map((row) => row.lastElementChild?.textContent);
    const before = button("Open")?.disabled;
    act(() => rows()[1]?.click());
    await press("Open");
    expect([said, before, launched()]).toEqual([
      ["/work/app · open as agent-1", "/work/app · working", "/work/app · idle"],
      true,
      [expect.objectContaining({ ...COMMON, remote: { session: "ses_2" } })],
    ]);
    expect(launched()[0]).not.toHaveProperty("model");
  });

  it("leads to the agent that is on a session, and starts nothing", async () => {
    const { launched } = await pick();
    await toExisting();
    act(() => rows()[0]?.click());
    expect([
      window.location.pathname,
      document.querySelectorAll("[role=dialog]").length,
      launched(),
    ]).toEqual([`/agents/${wireId("agent", 1)}`, 0, []]);
  });

  it("shows those known that match at once, then what the computer finds", async () => {
    const { asked } = await pick({ there: answering(searched) });
    await toExisting();
    give(searchBox(), "LOGIN");
    const first = titles();
    await settled(SETTLED_MS);
    expect([first, titles(), query(asked().at(-1))]).toEqual([
      ["Fix the login"],
      ["An old login"],
      ["/v1/launchers/devbox/sessions", { search: "LOGIN", digest: DIGEST }],
    ]);
  });

  it("picks by Enter the first match no agent is on, and doesn't start it", async () => {
    const { launched } = await pick();
    await toExisting();
    act(() => {
      const enter = { key: "Enter", bubbles: true, cancelable: true };
      searchBox()?.dispatchEvent(new KeyboardEvent("keydown", enter));
    });
    expect([rows().map((row) => row.getAttribute("aria-current")), launched()]).toEqual([
      [null, "true", null],
      [],
    ]);
  });

  it("says why the computer can't be asked, and asks again with the launcher read again", async () => {
    const answers = [
      () => refusal("unavailable", "couldn't reach devbox. Its command said: no"),
      () => THERE,
    ];
    const { readLaunchers } = await pick({ there: answering(() => answers.shift()?.()) });
    const [said, times] = [alerts(), readLaunchers()];
    await press("Try again");
    expect([said, alerts(), readLaunchers() - times, labelled("Repository")]).toEqual([
      ["Couldn't reach devbox. Its command said: no"],
      [],
      1,
      expect.objectContaining({ value: "/work/app" }),
    ]);
  });

  it("puts a refusal of a new session's name under the name", async () => {
    await pick({ launch: () => refusal("conflict", "taken") });
    give(labelled("Name"), "fern");
    await press("Start");
    expect([alerts(), labelled("Name")?.getAttribute("aria-invalid")]).toEqual([["taken"], "true"]);
  });

  it("puts a refusal of a session that is there under the form, as it may be the session's", async () => {
    await pick({ launch: () => refusal("conflict", "taken") });
    await toExisting();
    act(() => rows()[1]?.click());
    give(labelled("Name"), "fern");
    await press("Open");
    expect([alerts(), labelled("Name")?.getAttribute("aria-invalid")]).toEqual([
      ["taken"],
      "false",
    ]);
  });

  it("opens the way there only once told to, says so meanwhile, and then lists what is there", async () => {
    const box = wayThere([{ state: "connecting", forSeconds: 80 }, { state: "connected" }]);
    const { posted, asked } = await pick({ launcher: devbox({ started: "changed" }), there: box });
    await press("Look");
    const before = [wayWords(), wayWords(2), posted()];
    await press("Connect");
    const meanwhile = [wayWords(), button("Connect") === undefined, button("Start")?.disabled];
    await settled(PACED_MS);
    const listed = asked().filter((path) => path.includes("/sessions?")).length;
    expect({ before, meanwhile, posted: posted(), listed }).toEqual({
      before: [
        "devbox isn't connected. Its command said: asleep",
        "The launcher devbox has changed since you last started it. Connect now runs devbox-up --wait.",
        [],
      ],
      meanwhile: ["Connecting to devbox… 1 min 20 s", true, true],
      posted: [{ digest: DIGEST }],
      listed: 2,
    });
    expect(labelled("Repository on devbox")).toHaveProperty("value", "/work/app");
  });

  it("says that it is still connecting to who comes back, and offers no second Connect", async () => {
    const still: LauncherConnection = { state: "connecting", forSeconds: 5 };
    await pick({ there: wayThere([still, still]) });
    await press("Connect");
    const first = wayWords();
    unmount();
    await pick({ there: wayThere([still, still], still) });
    const words = "Connecting to devbox… 5 s";
    expect([first, wayWords(), button("Connect")]).toEqual([words, words, undefined]);
  });

  it("says why it couldn't connect, and offers it again", async () => {
    await pick({ there: wayThere([{ state: "failed", why: "Its command said: no box is free" }]) });
    await press("Connect");
    expect([wayWords(), button("Connect")?.disabled]).toEqual([
      "devbox isn't connected. Its command said: no box is free",
      false,
    ]);
  });

  it("offers Connect where the way was lost before the start", async () => {
    await pick({ there: thereOnce(), launch: ASLEEP });
    await press("Start");
    expect([button("Connect")?.disabled, button("Start")?.disabled]).toEqual([false, true]);
  });
});
