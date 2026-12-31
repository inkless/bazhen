// @vitest-environment happy-dom
import type { AgentMessage } from "@bazhen/protocol/web";
import { treeRoom } from "@bazhen/web-ui/page-tree.fixture.ts";
import { act, createElement } from "react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { mounted, needRow, needsBody } from "../needs-you/needs.fixture.ts";
import {
  eitherOf,
  fileAt,
  holding,
  keepingNotes,
  notesOnceSet,
  pinning,
  shelving,
} from "../task-files/task-files.fixture.ts";
import { press as pressed, refusing, settle } from "../tasks/forms.fixture.ts";
import { navigateWithin } from "../../shell/router.tsx";
import type { SizeClass } from "../../shell/Shell.tsx";
import { AgentPanel } from "./AgentPanel.tsx";
import { fleetBody, tasksBody, wireAgent } from "../fleet/fleet.fixture.ts";
import { readTask, taskBody } from "../tasks/tasks.fixture.ts";
import {
  NOW,
  agentBody,
  ago,
  listedLauncher,
  messagesPage,
  wireCard,
  wireId,
  wireLive,
  wireMessage,
  wireShell,
} from "./agent.fixture.ts";
import { buttons, press } from "./page.fixture.ts";

const { mount, unmount } = mounted();
afterEach(() => {
  vi.restoreAllMocks();
  unmount();
  vi.useRealTimers();
  window.history.replaceState(null, "", "/");
});

type Page = ReturnType<typeof mount>;

/** Each action asked of the daemon: its path, and what it says. */
const actsOf = ({ sent }: Page["fake"]) =>
  sent.flatMap((s) => (s.type === "act" ? [[s.path, s.body]] : []));

/** The first subscription `page` opened for `view`. */
const subOf = ({ fake }: Page, view: string) =>
  fake.sent.flatMap((s) => (s.type === "open" && s.view === view ? [s.sub] : []))[0] ?? 0;

/** Draws Details of agent 1 into `page`, its tasks answered with `tasks`, in a window of `size`. */
function drawn(page: Page, tasks = tasksBody({}), size: SizeClass = "large") {
  page.render(createElement(AgentPanel, { id: wireId("agent", 1), size, now: NOW }));
  act(() => page.fake.view(subOf(page, "work.assignments"), tasks));
  return page;
}

/** Answers for each folder that it is empty, and all else with `rest`. */
const holdingNone = (rest: unknown) => (path: string) =>
  path.endsWith("/files") ? { files: [], more: false } : rest;

/** Details of agent 1 as `body` has it, once its folders are read, which are empty, and its task can't be. */
async function panel(body = agentBody(), tasks = tasksBody({})) {
  const page = drawn(mount(holdingNone({ agentId: wireId("agent", 1), eventIds: [] })), tasks);
  act(() => page.fake.view(1, body));
  const task = subOf(page, "work.task");
  if (task !== 0) act(() => page.fake.gone(task, "unavailable"));
  await settle();
  return page;
}

const named = () => buttons().map((button) => button.textContent);

/** Which of Pin and Unpin it offers. */
const pins = () => named().filter((name) => name === "Pin" || name === "Unpin");

/** The last fact Details has: its name, and what it says. */
const lastFact = () => [
  [...document.querySelectorAll(".agent-facts dt")].at(-1)?.textContent,
  [...document.querySelectorAll(".agent-facts dd :is(code, .agent-cwd)")].at(-1)?.textContent,
];

/** Details once a view that had answered fails: the reason said, its facts, its buttons. */
const failing = async (reason: "unavailable" | "not_found") => {
  const { fake } = await panel();
  act(() => fake.tell({ type: "gone", sub: 1, gen: fake.opened(1).gen, reason }));
  const seen = [
    document.querySelector("[role=alert]")?.textContent,
    document.querySelector(".agent-details dl")?.textContent?.startsWith("Name"),
    named(),
  ];
  unmount();
  return seen;
};

/** Answers each read of the launchers with the next of `lists`, and refuses all else with `error`. */
const refusingStarts = (lists: object[], error: Error) => (path: string) =>
  path === "/v1/launchers" ? { launchers: [lists.shift()], problem: null } : Promise.reject(error);

const posted = (sent: ReturnType<typeof mount>["fake"]["sent"]) =>
  sent.flatMap((s) => (s.type === "act" ? [s.body] : []));

const respawn = () =>
  act(async () =>
    [...document.querySelectorAll("button")].find((b) => b.textContent === "Respawn")?.click(),
  );

/** Answers each read of the launchers with the next of `lists`, beside one of another name. */
const starting = (lists: object[]) => (path: string) =>
  path === "/v1/launchers"
    ? { launchers: [listedLauncher({ name: "x" }), lists.shift()], problem: null }
    : messagesPage([]);

const launcherReads = ({ fake }: ReturnType<typeof mount>) =>
  fake.sent.filter((s) => s.type === "get" && s.path === "/v1/launchers").length;

/** The mailbox reads `page` made. */
const mailReads = ({ fake }: ReturnType<typeof mount>) =>
  fake.sent.filter((s) => s.type === "get" && s.path.endsWith("/messages"));

/** The links to a task's page: what each says, and where it goes. */
const taskLinks = (within: string) =>
  [...document.querySelectorAll(`${within} a[href^="/tasks/"]`)].map((a) => [
    a.textContent,
    a.getAttribute("href"),
  ]);

const headings = () => [...document.querySelectorAll("h3")].map((h) => h.textContent);

const PAGE = `/agents/${wireId("agent", 1)}`;

/** Details of agent 1, `tasks` its own, once its folder is read as `answer` says. */
async function withFiles(
  answer: (path: string) => unknown,
  tasks = tasksBody({}),
  card: Parameters<typeof wireCard>[0] = {},
  size: SizeClass = "large",
) {
  const page = drawn(mount(answer), tasks, size);
  act(() => page.fake.view(1, agentBody({ card: wireCard(card) })));
  await settle();
  const texts = (selector: string) =>
    [...page.element.querySelectorAll(selector)].map((e) => e.textContent);
  const follow = async (name: string) => {
    const link = [...page.element.querySelectorAll("a")].find((a) => a.textContent === name);
    link?.focus();
    act(() => link?.click());
    await settle();
  };
  return { ...page, texts, follow };
}

/** What Details say of the agent's notes, no line being none. */
const notesLine = (texts: (selector: string) => (string | null)[]) => {
  const names = texts(".agent-facts dt");
  return texts(".agent-facts dd").filter((_, n) => names[n] === "Notes");
};

/** What Details say of the notes of an agent that has no folder, `card` what else it is. */
async function unsetNotesOf(card: Parameters<typeof wireCard>[0]) {
  const { texts } = await withFiles(keepingNotes(null, []), tasksBody({}), card);
  const lines = notesLine(texts);
  unmount();
  return lines;
}

/** Types `folder` in the field that is open, as React hears it. */
const typeFolder = (folder: string) =>
  act(() => {
    const input = document.querySelector<HTMLInputElement>('input[aria-label="Folder"]');
    if (input !== null) Reflect.set(HTMLInputElement.prototype, "value", folder, input);
    input?.dispatchEvent(new Event("input", { bubbles: true }));
  });

/** Six files, each written to an hour before the one ahead of it. */
const SIX = ["d.md", "a.md", "c.md", "b.html", "f.md", "e.md"].map((path, i) =>
  fileAt(path, { modifiedAt: ago(3600 * (i + 1)) }),
);

/** `SIX`, and two written to before them. */
const EIGHT = [
  ...SIX,
  ...["g.md", "status.html"].map((path, i) => fileAt(path, { modifiedAt: ago(3600 * (i + 7)) })),
];

/** Presses the pin of the file at `path` with a mouse, or a finger. */
async function pressPin(path: string, pointerType = "mouse") {
  const pin = document.querySelector(`button[aria-label="Unpin ${path}"]`);
  const init = { bubbles: true, pointerId: 1, pointerType, width: 1, height: 1, button: 0 };
  act(() => {
    pin?.dispatchEvent(new PointerEvent("pointerdown", init));
    pin?.dispatchEvent(new PointerEvent("pointerup", init));
    pin?.dispatchEvent(new PointerEvent("click", { ...init, detail: 1 }));
  });
  await settle();
}

/** The file marked in the list over an open one, in a popover and in a sheet, in a window of `size`. */
async function listedIn(size: SizeClass) {
  const takeRoom = treeRoom();
  const page = await withFiles(shelving(SIX, { "a.md": "x" }), undefined, undefined, size);
  await page.follow("a.md");
  act(() => page.element.querySelector<HTMLElement>(".agent-file h1 button")?.click());
  await settle();
  const seen = [".popover", ".sheet"].map((over) => {
    const row = document.querySelector(`${over} [role=dialog] a[aria-current]`);
    return row?.querySelector(":scope > span")?.firstChild?.textContent ?? null;
  });
  unmount();
  takeRoom();
  window.history.replaceState(null, "", "/");
  return seen;
}

/** Where an element is on a page that has only a tree's rows far down in it. */
function farDown(this: Element) {
  return new DOMRect(0, this.matches(":has(> .page-tree)") ? 5_000 : 0);
}

/** Details of agent 1 on `tasks`, each folder's files read only once `answer` gives them. */
function partsOf(tasks: ReturnType<typeof tasksBody>) {
  const waiting = new Map<string, (files: object) => void>();
  const page = drawn(
    mount((path) =>
      path.endsWith("/files")
        ? new Promise((resolve) => waiting.set(path, resolve))
        : messagesPage([]),
    ),
    tasks,
  );
  const answer = (path: string, name: string) =>
    act(async () => {
      // A read is only on its way once what asked for it is done.
      await vi.advanceTimersByTimeAsync(0);
      waiting.get(path)?.({ files: [fileAt(name)], more: false });
      await vi.advanceTimersByTimeAsync(0);
    });
  /** The files listed, and the agent's own part, in the order they are drawn. */
  const parts = () =>
    [...page.element.querySelectorAll(".task-row-title, .agent-details h3")]
      .map((e) => e.textContent)
      .filter((text) => text !== null && (text.endsWith(".md") || text === "Agent"));
  return { page, answer, parts };
}

/** As `partsOf`, once all is read: "own.md" in the agent's folder, "plan.md" in its task's if it has one. */
async function readParts(tasks: ReturnType<typeof tasksBody>) {
  const drawnParts = partsOf(tasks);
  const { page, answer } = drawnParts;
  act(() => page.fake.view(1, agentBody()));
  const task = subOf(page, "work.task");
  if (task !== 0) act(() => page.fake.view(task, taskBody(readTask({}))));
  await answer(`/v1/agents/${wireId("agent", 1)}/files`, "own.md");
  await answer(`/v1/tasks/${wireId("task", 1)}/files`, "plan.md");
  return drawnParts;
}

describe("AgentPanel", () => {
  it("lists the files of an agent without a task over the agent, and none where it has none", async () => {
    const { texts } = await withFiles(holding([fileAt("about-me.html")]));
    expect([texts("h3").slice(0, 2), texts(".task-row-title")]).toEqual([
      ["Files", "Agent"],
      ["about-me.html"],
    ]);
    unmount();
    expect((await withFiles(holding([]))).texts("h3")[0]).toBe("Agent");
  });

  it("lists the five written to last, no old version among them, and leads to all in the notebook", async () => {
    const copy = fileAt("handoffs/a.md", { modifiedAt: ago(1), kept: true });
    const { element, texts, follow } = await withFiles(holding([copy, ...SIX]));
    const latest = [texts(".task-part-head"), texts(".task-row-title")];
    await follow("All 7 files");
    expect([latest, window.location.pathname, element.querySelector(".agent-file")]).toEqual([
      [["FilesAll 7 files"], ["d.md", "a.md", "c.md", "b.html", "f.md"]],
      "/notebook/tasks/LK-214/d.md",
      null,
    ]);
  });

  it("lists the files pinned first, in the order they were pinned, then the five written to last of the rest", async () => {
    const { texts, element } = await withFiles(pinning(EIGHT, ["status.html", "a.md"]));
    const marked = [...element.querySelectorAll('.task-row:has([aria-label="Pinned"]) a')];
    expect([texts(".task-row-title"), marked.map((link) => link.textContent)]).toEqual([
      ["status.html", "a.md", "d.md", "c.md", "b.html", "f.md", "e.md"],
      ["status.html", "a.md"],
    ]);
    expect(texts(".task-part-head")).toEqual(["FilesAll 8 files"]);
  });

  it("unpins the file whose pin is pressed, and opens none", async () => {
    const { texts, fake } = await withFiles(pinning(EIGHT, ["status.html"]));
    await pressPin("status.html");
    expect([actsOf(fake), texts(".task-row-title"), window.location.pathname]).toEqual([
      [["/v1/notebook-pins", { address: fileAt("status.html").address, pinned: false }]],
      ["d.md", "a.md", "c.md", "b.html", "f.md"],
      "/",
    ]);
  });

  it("opens a pinned file at a finger's press of its pin, as beside it", async () => {
    const { texts } = await withFiles(pinning(EIGHT, ["status.html"]));
    await pressPin("status.html", "touch");
    expect([texts(".reader-title .reader-name"), window.location.pathname]).toEqual([
      ["status.html"],
      `${PAGE}/files/tasks/LK-214/status.html`,
    ]);
  });

  it("unpins the open file by a button, and pins it again by the same one, which says whether it is", async () => {
    const page = await withFiles(pinning(EIGHT, ["status.html"]));
    await page.follow("status.html");
    const button = () => page.element.querySelector('[aria-label="Pin status.html"]');
    const seen = [button()?.getAttribute("aria-pressed")];
    for (const _ of ["unpinned", "pinned"]) {
      act(() => void button()?.dispatchEvent(new MouseEvent("click", { bubbles: true })));
      await settle();
      seen.push(button()?.getAttribute("aria-pressed"));
    }
    const { address } = fileAt("status.html");
    const acts = actsOf(page.fake).filter(([path]) => path === "/v1/notebook-pins");
    expect([seen, acts]).toEqual([
      ["true", "false", "true"],
      [
        ["/v1/notebook-pins", { address, pinned: false }],
        ["/v1/notebook-pins", { address, pinned: true }],
      ],
    ]);
  });

  it("leaves a web page's text to the notebook, for the room its button took", async () => {
    const page = await withFiles(holding(EIGHT, { "b.html": "<p>Fine</p>" }));
    await page.follow("b.html");
    await vi.waitFor(async () => {
      await settle();
      expect(page.element.querySelector("iframe")).not.toBeNull();
    });
    expect(page.texts(".reader-head > button").filter((name) => name !== "")).toEqual([]);
  });

  it("says why a file couldn't be unpinned, and lists it as it was", async () => {
    const { texts } = await withFiles(pinning(EIGHT, ["status.html"], "The store is shut."));
    await pressPin("status.html");
    const said = [...document.querySelectorAll(".toast")].map((toast) => toast.textContent);
    expect([said, texts(".task-row-title")[0]]).toEqual([
      [expect.stringMatching(/^Unpin didn't go through for status\.html\..*The store is shut\./)],
      "status.html",
    ]);
  });

  it("leads to all the files, not saying how many, where the list may not be whole", async () => {
    const { texts } = await withFiles(holding(SIX.slice(3), {}, true));
    expect(texts(".task-part-head")).toEqual(["FilesAll files"]);
  });

  it("opens the agent's own file in Details' place, a page of HTML too, and goes back to it", async () => {
    const answer = holding([fileAt("about-me.html")], { "about-me.html": "<b>Me</b>" });
    const { element, texts, follow } = await withFiles(answer);
    await follow("about-me.html");
    const opened = [
      element.querySelector("iframe")?.getAttribute("srcdoc")?.includes("<b>Me</b>"),
      element.querySelector(".agent-details")?.closest("[hidden]") !== null,
      texts(".reader-title p > span:first-child"),
      window.location.pathname,
    ];
    await follow("Back");
    expect(opened).toEqual([true, true, ["@lark-3"], `${PAGE}/files/tasks/LK-214/about-me.html`]);
    expect([element.querySelector(".agent-file"), document.activeElement?.textContent]).toEqual([
      null,
      "about-me.html",
    ]);
  });

  it("lists the files under an open one's name, and in a sheet in a compact window alone", async () => {
    expect(await listedIn("large")).toEqual(["a.md", null]);
    expect(await listedIn("compact")).toEqual([null, "a.md"]);
  });

  it("brings the open file into sight among many", async () => {
    const files = Array.from({ length: 40 }, (_, i) => fileAt(`${i}.md`));
    const takeRoom = treeRoom();
    const { element, follow } = await withFiles(shelving(files, { "0.md": "x" }));
    await follow("0.md");
    const scrolledTo = vi.spyOn(Element.prototype, "scrollTo").mockReturnValue(undefined);
    const sheet = document.head.appendChild(document.createElement("style"));
    sheet.textContent = ".popover-body { overflow-y: auto; }";
    vi.spyOn(Element.prototype, "getBoundingClientRect").mockImplementation(farDown);
    act(() => element.querySelector<HTMLElement>(".agent-file h1 button")?.click());
    await settle();
    sheet.remove();
    takeRoom();
    // The first row's top, in the middle of a pane 4,000 px high.
    expect(scrolledTo).toHaveBeenLastCalledWith(0, 3_016);
  });

  it("links to the agent's own file at its page in the notebook, and leads there from the open one", async () => {
    window.history.replaceState(null, "", PAGE);
    const { element, texts, follow } = await withFiles(
      holding([fileAt("a.txt", { address: "leads/lark-3/a.txt" })], { "a.txt": "x" }),
    );
    const row = element.querySelector(".task-row-title");
    await follow("a.txt");
    const inPlace = [texts(".reader-text"), window.location.pathname];
    await follow("Open in the notebook");
    const at = "/notebook/leads/lark-3/a.txt";
    expect([row?.getAttribute("href"), inPlace]).toEqual([
      at,
      [["x"], `${PAGE}/files/leads/lark-3/a.txt`],
    ]);
    expect(window.location.pathname).toBe(at);
  });

  it("tells an agent's own files from its task's, and opens each from its own folder", async () => {
    const task = holding([fileAt("plan.md", { address: "task/plan.md" })], {
      "plan.md": "The task's",
    });
    const own = holding([fileAt("plan.md", { address: "own/plan.md" })], { "plan.md": "Its own" });
    const page = await withFiles(eitherOf(task, own), tasksBody({ 1: "Merge the log" }));
    act(() => page.fake.view(subOf(page, "work.task"), taskBody(readTask())));
    await settle();
    const heads = page.texts(".task-part-head");
    const read = [];
    for (const row of [0, 1]) {
      act(() => page.element.querySelectorAll<HTMLElement>(".task-line a")[row]?.click());
      await settle();
      read.push(page.texts(".agent-file .md"));
      await page.follow("Back");
    }
    expect(heads.filter((head) => head?.includes("iles"))).toEqual(["Files1", "Its own files1"]);
    expect(read).toEqual([["The task's"], ["Its own"]]);
  });

  it.each([
    { holds: "nothing", files: [], more: false, said: "lark/notes/sizenothing in it yetChange" },
    { holds: "what can't be listed", files: [], more: true, said: "lark/notes/sizeChange" },
    { holds: "a page", files: [fileAt("size.html")], more: false, said: "lark/notes/sizeChange" },
  ])("names the folder set on an agent, which holds $holds", async ({ files, more, said }) => {
    const { texts } = await withFiles(keepingNotes("lark/notes/size", files, more));
    expect(notesLine(texts)).toEqual([said]);
  });

  it("lists the files of a folder as it is set, without waiting for the next time they are read", async () => {
    const { texts } = await withFiles(notesOnceSet("lark/notes/size", [fileAt("size.html")]));
    const before = texts(".task-row-title");
    await pressed("Set");
    typeFolder("lark/notes/size");
    await pressed("Save");
    expect([before, texts(".task-row-title"), notesLine(texts)]).toEqual([
      [],
      ["size.html"],
      ["lark/notes/sizeChange"],
    ]);
  });

  it("offers to set the folder of an agent at work, not of one that has ended or is on another computer", async () => {
    const atWork = await unsetNotesOf({});
    const hasEnded = await unsetNotesOf({ state: "closed" });
    const isElsewhere = await unsetNotesOf({ remote: { folder: "/w" } });
    expect({ atWork, hasEnded, isElsewhere }).toEqual({
      atWork: ["No folderSet"],
      hasEnded: [],
      isElsewhere: [],
    });
  });

  it.each([
    { from: "the page", selector: "body", isTaken: true },
    { from: "a terminal typed in", selector: ".xterm-helper-textarea", isTaken: false },
  ])("opens the file its address names, and takes focus there from $from: $isTaken", async (at) => {
    window.history.replaceState(null, "", `${PAGE}/files/tasks/LK-214/a.txt`);
    const terminal = document.createElement("div");
    terminal.className = "terminal-host";
    const input = terminal.appendChild(document.createElement("textarea"));
    input.className = "xterm-helper-textarea";
    document.body.append(terminal);
    document.querySelector<HTMLElement>(at.selector)?.focus();
    const { texts } = await withFiles(holding([fileAt("a.txt")], { "a.txt": "x" }));
    const active = document.activeElement;
    terminal.remove();
    expect(texts(".reader-text")).toEqual(["x"]);
    expect(active?.closest(".agent-file") !== null).toBe(at.isTaken);
  });

  it("says that a file its address names can't be looked for, and still leads back", async () => {
    window.history.replaceState(null, "", `${PAGE}/files/tasks/LK-214/a.txt`);
    const { texts } = await withFiles(refusing("/files", [null, "no answer"]));
    expect(texts(".agent-file :is(.error-state-message, a)")).toEqual([
      "Couldn't list the agent's files: no answer",
      "Back to the agent",
      "Look in the notebook",
    ]);
  });

  it("says why an agent's own files can't be listed", async () => {
    const { texts } = await withFiles(refusing("/files", [null, "no answer"]));
    expect(texts(".task-part > p")).toEqual(["Couldn't list the agent's files: no answer"]);
  });

  it("names each shell a close would end, by its label if it has no name, leaving out one already closing", async () => {
    const shells = [
      wireShell(1, "pnpm dev"),
      wireShell(2, null),
      wireShell(3, null, { state: "closing" }),
      wireShell(4, null, { name: null, label: "lark" }),
    ];
    await panel(agentBody({ shells, fields: { shellCount: 6 } }));
    press("Close…");
    expect([
      [...document.querySelectorAll(".agent-close-shells label")].map((l) => l.textContent),
      document.body.textContent?.includes("2 more of its shells close too."),
    ]).toEqual([["Keep shell 1 (pnpm dev is running)", "Keep shell 2", "Keep lark"], true]);
  });

  it("names the agent that started it, or says another did when the daemon has no name for it", async () => {
    const said = [];
    for (const over of [{}, { launchedByLabel: null }]) {
      await panel(agentBody({ card: wireCard(over) }));
      // Under what it was started as, which is a link of its own.
      const link = [...document.querySelectorAll('.agent-facts a[href^="/agents/"]')].at(-1);
      said.push([link?.textContent, link?.getAttribute("href")]);
      unmount();
    }
    const href = `/agents/${wireId("agent", 2)}`;
    expect(said).toEqual([
      ["agent @lark-lead", href],
      ["Another agent", href],
    ]);
  });

  it("says the effort it runs at now, else its launch's, and none on a model that is said to take none", async () => {
    const said = [];
    for (const usage of [
      { model: "Opus 5.6", effort: "low" },
      { model: "Haiku 5.5" },
      { contextUsedPercent: 47 },
    ]) {
      const card = wireCard({ model: "opus", effort: "high" });
      await panel(agentBody({ card, live: { ...wireLive(), usage } }));
      const harness = [...document.querySelectorAll(".agent-facts dt")].find(
        ({ textContent }) => textContent === "Harness",
      );
      said.push(harness?.nextElementSibling?.textContent);
      unmount();
    }
    expect(said).toEqual([
      "Claude Code · Opus 5.6 · low effort",
      "Claude Code · Haiku 5.5",
      "Claude Code · opus · high effort",
    ]);
  });

  it("counts the tokens its harness reports against the size its launch set, once it reports them", async () => {
    const usage = {
      contextUsedPercent: 47,
      contextUsedTokens: 142_000,
      contextWindowTokens: 1_000_000,
    };
    const said = [];
    for (const used of [usage, { contextUsedPercent: 47 }, {}]) {
      const live = { ...wireLive(), usage: used };
      await panel(agentBody({ card: wireCard({ compactWindowTokens: 300_000 }), live }));
      said.push(document.querySelector(".agent-facts .meter")?.parentElement?.textContent);
      unmount();
    }
    expect(said).toEqual([
      "47% · 142k of 300k tokensShortened at 300k, window 1M",
      "47%",
      undefined,
    ]);
  });

  it("draws nothing before the agent's task and both folders are read, and then all at once", async () => {
    vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"], shouldAdvanceTime: true });
    const { page, answer, parts } = partsOf(tasksBody({ 1: "Merge the log" }));
    const seen: unknown[] = [parts()];
    act(() => page.fake.view(1, agentBody()));
    seen.push(parts());
    act(() => page.fake.view(subOf(page, "work.task"), taskBody(readTask({}))));
    seen.push(parts());
    await answer(`/v1/agents/${wireId("agent", 1)}/files`, "own.md");
    seen.push(parts());
    await answer(`/v1/tasks/${wireId("task", 1)}/files`, "plan.md");
    expect([seen, parts()]).toEqual([
      [[], [], [], []],
      ["plan.md", "own.md", "Agent"],
    ]);
    // Another task it is given meanwhile takes nothing away that is drawn.
    act(() => page.fake.view(subOf(page, "work.assignments"), tasksBody({ 2: "Tag it" })));
    expect(parts().at(-1)).toBe("Agent");
  });

  it("is drawn without a folder that doesn't answer, whose files come in once they are read", async () => {
    vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"], shouldAdvanceTime: true });
    const { page, answer, parts } = partsOf(tasksBody({}));
    act(() => page.fake.view(1, agentBody()));
    await act(() => vi.advanceTimersByTimeAsync(200));
    const before = parts();
    await act(() => vi.advanceTimersByTimeAsync(50));
    const without = parts();
    await answer(`/v1/agents/${wireId("agent", 1)}/files`, "own.md");
    expect([before, without, parts()]).toEqual([[], ["Agent"], ["own.md", "Agent"]]);
  });

  it.each([
    { who: "an agent with a task", tasks: { 1: "Merge the log" }, had: ["plan.md", "own.md"] },
    { who: "an agent without one", tasks: {}, had: ["own.md"] },
  ])("is drawn at once on going back to $who, with the files it had", async ({ tasks, had }) => {
    vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"], shouldAdvanceTime: true });
    const { page, answer, parts } = await readParts(tasksBody(tasks));
    const before = parts();
    page.render(null);
    const away = parts();
    page.render(createElement(AgentPanel, { id: wireId("agent", 1), size: "large", now: NOW }));
    const back = parts();
    await answer(`/v1/agents/${wireId("agent", 1)}/files`, "new.md");
    expect([before, away, back]).toEqual([[...had, "Agent"], [], [...had, "Agent"]]);
    expect(parts()).toEqual([...had.slice(0, -1), "new.md", "Agent"]);
  });

  it("waits for the agent's tasks before it draws the agent, and draws it without where they fail", async () => {
    const page = mount();
    page.render(createElement(AgentPanel, { id: wireId("agent", 1), size: "large", now: NOW }));
    act(() => page.fake.view(1, agentBody()));
    const before = named();
    act(() => page.fake.gone(subOf(page, "work.assignments"), "unavailable"));
    await settle();
    expect([before, named().slice(0, 1), document.querySelector(".agent-task")]).toEqual([
      [],
      ["Rename"],
      null,
    ]);
  });

  it("has nothing of a task for an agent that never had one", async () => {
    const page = await panel();
    expect([
      document.querySelector(".agent-task"),
      taskLinks("body"),
      subOf(page, "work.task"),
    ]).toEqual([null, [], 0]);
  });

  it("shows the task given last over the agent, and only links to the others it holds", async () => {
    const page = await panel(agentBody(), tasksBody({ 1: "Merge the log", 2: "Tag the release" }));
    const [first, second] = [wireId("task", 1), wireId("task", 2)];
    expect([headings()[0], page.fake.opened(subOf(page, "work.task")).args]).toEqual([
      "Tag the release",
      { id: second },
    ]);
    expect([taskLinks(".agent-task"), taskLinks(".agent-facts")]).toEqual([
      [["Open the task", `/tasks/${second}`]],
      [["Merge the log", `/tasks/${first}`]],
    ]);
  });

  it("shows the task the agent finished its part of last, where it holds none", async () => {
    const { lists, fields } = tasksBody({ 1: "Merge the log" });
    const last = lists.assignments?.[0];
    await panel(agentBody(), { lists: { assignments: [] }, fields: { ...fields, last } });
    expect([headings()[0], taskLinks(".agent-facts")]).toEqual(["Merge the log", []]);
  });

  it("reads an agent's launcher anew at each start, and reads none for an agent without one", async () => {
    const lists = [listedLauncher(), listedLauncher({ started: "yes" })];
    const page = mount(starting(lists));
    const show = (over: object) =>
      act(async () => page.fake.view(1, agentBody({ card: wireCard(over) })));
    drawn(page);
    const seen = [];
    for (const over of [
      {},
      { launcher: "claude-gateway" },
      { launcher: "claude-gateway", generation: 4 },
    ]) {
      await show(over);
      seen.push([launcherReads(page), document.querySelector(".agent-launcher")?.textContent]);
    }
    expect(seen).toEqual([
      [0, undefined],
      [1, "Respawn runs wrapper claude."],
      [2, undefined],
    ]);
  });

  it("shows what an agent's launcher has become once a start through it as it was is refused", async () => {
    const lists = [
      listedLauncher({ started: "yes", digest: "1".repeat(64) }),
      listedLauncher({ started: "changed", digest: "2".repeat(64), command: ["moved", "claude"] }),
    ];
    const changed = Object.assign(new Error(), {
      problem: { code: "launcher_changed", message: "it runs `moved claude` now" },
    });
    const page = mount(refusingStarts(lists, changed));
    drawn(page);
    await act(async () =>
      page.fake.view(1, agentBody({ card: wireCard({ launcher: "claude-gateway" }) })),
    );
    const before = document.querySelector(".agent-launcher")?.textContent;
    await respawn();
    const after = document.querySelector(".agent-launcher")?.textContent;
    await respawn();
    const sent = posted(page.fake.sent);
    expect([before, after, sent]).toEqual([
      undefined,
      expect.stringContaining(
        "has changed since you last started it. Respawn now runs moved claude",
      ),
      [
        expect.objectContaining({ launcherDigest: "1".repeat(64) }),
        expect.objectContaining({ launcherDigest: "2".repeat(64) }),
      ],
    ]);
  });

  it("says an agent's launcher couldn't be read, beside what would start it", async () => {
    const page = mount(() =>
      Promise.reject(
        Object.assign(new Error(), { problem: { code: "unavailable", message: "no answer" } }),
      ),
    );
    drawn(page);
    await act(async () =>
      page.fake.view(1, agentBody({ card: wireCard({ launcher: "claude-gateway" }) })),
    );
    expect(document.querySelector(".agent-launcher")?.textContent).toBe(
      "Couldn't read its launcher: no answer",
    );
  });

  it("offers no command for an agent with no generation to name", async () => {
    await panel(
      agentBody({ card: wireCard({ generation: null, terminalId: null, terminalState: null }) }),
    );
    expect(named().filter((name) => name !== "Rename")).toEqual(["Agent messages "]);
  });

  it("says why its view failed over what it had, and offers nothing of an agent that is gone", async () => {
    expect([await failing("unavailable"), await failing("not_found")]).toEqual([
      [
        "Couldn't read the agent: the daemon can't build this view now",
        true,
        ["Rename", "Respawn", "Close…", "Agent messages "],
      ],
      ["Couldn't read the agent: what this view shows no longer exists", true, ["Agent messages "]],
    ]);
  });

  it("says the messages of an agent gone before they were read can't be, not that it reads them", async () => {
    const page = drawn(mount(holdingNone(new Promise(() => undefined))));
    const { fake } = page;
    act(() => fake.view(1, agentBody()));
    await settle();
    act(() => fake.gone(1, "not_found"));
    press("Agent messages");
    const said = [...document.querySelectorAll(".agent-messages-body p")].map((p) => p.textContent);
    expect(said.slice(1)).toEqual(["Couldn't read the latest messages: it no longer exists"]);
  });

  it("calls an agent with no name by its project, in its facts and as it asks to close it", async () => {
    await panel(agentBody({ card: wireCard({ name: "" }) }));
    press("Close…");
    const called = `lark (${wireId("agent", 1).slice(-6)})`;
    expect([
      document.querySelector(".agent-name-shown")?.textContent,
      document.querySelector("[role=alertdialog] h2, [role=dialog] h2")?.textContent,
    ]).toEqual([called, `Close ${called}?`]);
  });

  it("offers Pin or Unpin, as the fleet says, and neither before the fleet is read", async () => {
    const page = await panel();
    const seen = [pins()];
    for (const [pinned, offered] of [
      [false, "Pin"],
      [true, "Unpin"],
    ] as const) {
      const body = fleetBody([wireAgent(1, { pinned })]);
      act(() => page.fake.view(subOf(page, "agents"), body));
      seen.push(pins());
      press(offered);
    }
    await act(async () => Promise.resolve());
    expect(seen).toEqual([[], ["Pin"], ["Unpin"]]);
    expect(posted(page.fake.sent)).toEqual([
      expect.objectContaining({ pinned: true }),
      expect.objectContaining({ pinned: false }),
    ]);
  });

  it("offers no Rename once the agent has ended", async () => {
    await panel(agentBody({ card: wireCard({ state: "closed", commands: [] }) }));
    expect(named()).toEqual(["Agent messages "]);
  });

  it("says how to attach to its terminal after its directory, unless it can't be or is gone", async () => {
    const command = "bazhen terminals attach term_1";
    const said = [];
    for (const attachCommand of [command, null]) {
      const { fake } = await panel(agentBody({ card: wireCard({ attachCommand }) }));
      const before = lastFact();
      act(() => fake.tell({ type: "gone", sub: 1, gen: fake.opened(1).gen, reason: "not_found" }));
      said.push([before, lastFact()]);
      unmount();
    }
    const directory = ["Directory", "/home/ada/src/lark"];
    expect(said).toEqual([
      [["Attach", command], directory],
      [directory, directory],
    ]);
  });

  it("asks for what is pressed, of the agent as it was seen", async () => {
    const { fake } = await panel();
    await act(async () => press("Respawn"));
    expect(fake.sent.filter((s) => s.type === "act")).toEqual([
      {
        type: "act",
        path: `/v1/agents/${wireId("agent", 1)}/respawn`,
        body: { generation: 3 },
        key: "key-1",
      },
    ]);
  });

  it("lists what went through Bazhen among what SendMessage sent, under how many there are", async () => {
    const message: AgentMessage = {
      id: wireId("msg", 1),
      sender: { kind: "agent", agentId: wireId("agent", 1) },
      to: wireId("agent", 2),
      text: "Ready for review.",
      state: "queued",
      sentAt: ago(45),
      settledAt: null,
    };
    const page = mount(() => messagesPage([wireMessage(1), message]));
    drawn(page);
    await act(async () => page.fake.view(1, agentBody()));
    await act(async () =>
      page.fake.view(subOf(page, "agents"), fleetBody([wireAgent(2, { name: "lark-lead" })])),
    );
    press("Agent messages 2 · last 30s");
    expect([...document.querySelectorAll(".agent-message-head")].map((h) => h.textContent)).toEqual(
      ["From agent @lark-lead30sSendMessage", "To agent @lark-lead45sWaiting"],
    );
  });

  it("reads no messages while the page is hidden, for an agent that is gone, or once closed", async () => {
    const page = await panel();
    const before = mailReads(page).length;
    page.host.page.shown = false;
    act(() => page.fake.up());
    const hidden = mailReads(page).length;
    act(() => page.fake.gone(1, "not_found"));
    act(() => page.host.show());
    const gone = mailReads(page).length;
    page.render(null);
    act(() => page.fake.up());
    expect([before, hidden, gone, mailReads(page).length]).toEqual([1, 1, 1, 1]);
  });
});

const HELD = "A session on its screen doesn't have this agent's mode yet.";
const asked = (id: string) =>
  needRow(id, { kind: "question", actions: ["reply"], agentId: wireId("agent", 1) });
const open = ({ fake }: Page, ...ids: string[]) =>
  act(() => fake.view(fake.subOf("needs_you"), needsBody(ids.map(asked))));
/** The box of the first card in Details. */
const box = () => document.querySelector<HTMLTextAreaElement>(".agent-needs textarea");
const write = (words: string) =>
  act(() => {
    box()?.focus();
    Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, "value")?.set?.call(
      box(),
      words,
    );
    box()?.dispatchEvent(new Event("input", { bubbles: true }));
  });
const facts = () => [...document.querySelectorAll(".agent-facts dt")].map((e) => e.textContent);

/** Whether the cards are out of sight. */
const isHidden = () => document.querySelector(".agent-needs")?.closest("[hidden]") !== null;
/** Whether `first` stands before `then` on the page. */
const isBefore = (first: string, then: string) => {
  const all = [...document.querySelectorAll(`${first}, ${then}`)];
  return all.length > 1 && all[0]?.matches(first) === true;
};

describe("the cards of Needs you in Details", () => {
  it("stand over all else, and leave what the harness says it waits for", async () => {
    const activity = {
      value: "waiting_input" as const,
      source: "native" as const,
      confidence: 1,
      observedAt: ago(5),
      detail: HELD,
    };
    const page = await panel(agentBody({ live: { ...wireLive(), activity } }));
    open(page, "q");
    const isOver = isBefore("[data-need=q]", "h3, .agent-details");
    expect([facts().includes("Needs you"), isOver]).toEqual([true, true]);
  });

  it("keep the box and what is typed in it as the agent gets another task", async () => {
    const page = await panel(agentBody(), tasksBody({ 1: "Merge the log" }));
    open(page, "q");
    write("not yet");
    const had = box();
    act(() => page.fake.view(subOf(page, "work.assignments"), tasksBody({ 2: "Tag it" })));
    await settle();
    expect([document.activeElement === had, box()?.value]).toEqual([true, "not yet"]);
  });

  it("are out of sight while a file is open, with their words kept", async () => {
    const page = await panel();
    open(page, "q");
    write("not yet");
    const before = isHidden();
    act(() =>
      navigateWithin({ name: "agent", id: wireId("agent", 1), file: "tasks/LK-214/a.txt" }),
    );
    const during = isHidden();
    act(() => navigateWithin({ name: "agent", id: wireId("agent", 1) }));
    expect([before, during, isHidden(), box()?.value]).toEqual([false, true, false, "not yet"]);
  });
});
