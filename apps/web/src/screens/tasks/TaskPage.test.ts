// @vitest-environment happy-dom
import { treeRoom } from "@bazhen/web-ui/page-tree.fixture.ts";
import { act, createElement } from "react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { wireId } from "../../subjects/subjects.fixture.ts";
import { NOW, ago } from "../fleet/fleet.fixture.ts";
import { answered, mounted } from "../needs-you/needs.fixture.ts";
import { fileAt, shelving } from "../task-files/task-files.fixture.ts";
import { asksLevel } from "../../subjects/notebook-level.fixture.ts";
import { press, settle } from "./forms.fixture.ts";
import type { FolderFiles, Read } from "../../subjects/task-files.ts";
import { TaskPage, type TaskPageProps } from "./TaskPage.tsx";
import {
  endedAgent,
  holderRow,
  linkRow,
  namesOf,
  noteRow,
  pageAgent,
  pastRow,
  readTask,
  subtaskRow,
  waitRow,
} from "./tasks.fixture.ts";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const { mount, unmount } = mounted();
afterEach(() => {
  unmount();
  vi.restoreAllMocks();
});

const LARK = pageAgent(wireId("agent", 1), { label: "@lark-1", needsYou: true });

type Around = Partial<Pick<TaskPageProps, "agents" | "names" | "files" | "size">>;

/** The first agent in the fleet, and the second one Bazhen has no agent for. */
const AROUND: Around = { agents: [LARK], names: namesOf([], 2, 3) };

/** Answers level reads from the task's files as `shelving` does, and all else as `answered`. */
function levelsOfFiles(files: Read<FolderFiles> | undefined) {
  const list = files !== undefined && "data" in files ? (files.data?.files ?? []) : [];
  const shelves = shelving(list);
  return (path: string) => (asksLevel(path) ? shelves(path) : answered(path));
}

function page(task: TaskPageProps["task"], { size = "large", ...around }: Around = AROUND) {
  const { element, render, host, fake } = mount(levelsOfFiles(around.files));
  render(createElement(TaskPage, { task, size, ...around, now: NOW }));
  const texts = (selector: string) =>
    [...element.querySelectorAll(selector)].map((e) => e.textContent ?? "");
  /** The section headed or named `title`: each line said in it, and where its links go, by name. */
  const section = (title: string) => {
    const found = [...element.querySelectorAll("section")].find(
      (e) => (e.getAttribute("aria-label") ?? e.querySelector("h2")?.textContent) === title,
    );
    const links = [...(found?.querySelectorAll("a") ?? [])];
    return {
      says: [...(found?.querySelectorAll("p") ?? [])].map((e) => e.textContent),
      links: links.map((a) => [
        a.getAttribute("aria-label") ?? a.textContent,
        a.getAttribute("href"),
      ]),
    };
  };
  /** Each pane by its name, with what is in it from top to bottom. */
  const order = () =>
    [...element.querySelectorAll("[role=region]")].map((pane) => [
      pane.getAttribute("aria-label"),
      ...[...pane.querySelectorAll("h1, section, dl, .task-facts-line")].map(
        (e) => e.getAttribute("aria-label") ?? e.querySelector("h2")?.textContent ?? e.textContent,
      ),
    ]);
  return { element, host, fake, texts, section, order };
}

/** The task's folder with a file at each of `paths`. */
const listed = (...paths: string[]) => ({
  status: "ready" as const,
  data: { files: paths.map((path) => fileAt(path)), more: false },
});

/** The files the page asked for, in the order it did. */
const filesRead = ({ sent }: ReturnType<typeof mount>["fake"]) =>
  sent.flatMap((each) => (each.type === "file" ? [each.path] : []));

const agentPath = (n: number) => `/agents/${wireId("agent", n)}`;
const address = (n: number) => linkRow(n).address;
const shown = (n: number) => address(n).replace("https://", "");
const taskPath = (n: number) => `/tasks/${wireId("task", n)}`;

/** A large page `room` px wide, its edge, and how wide the column beside the text is drawn. */
function edged(room: number) {
  vi.spyOn(HTMLElement.prototype, "clientWidth", "get").mockReturnValue(room);
  const { element, fake } = page(readTask());
  const edge = () => element.querySelector("[role=separator]");
  const tell = (event: Event) => act(() => void edge()?.dispatchEvent(event));
  const drawn = () =>
    element.querySelector<HTMLElement>(".task-page-room")?.style.getPropertyValue("--task-side");
  const says = () =>
    ["aria-valuemin", "aria-valuenow", "aria-valuemax"].map((name) => edge()?.getAttribute(name));
  return { tell, drawn, says, fake };
}

const key = (type: string) => new KeyboardEvent(type, { key: "ArrowLeft", bubbles: true });

/** What the page's bar says of its parent, and where its links go. */
function bar(over: Partial<TaskPageProps["task"]["card"]>) {
  const { texts, element } = page(readTask({ card: over }));
  const links = [...element.querySelectorAll(".task-page-bar a")];
  return [texts(".task-page-parent"), links.map((a) => a.getAttribute("href"))];
}

const COMMANDS = {
  isPending: false,
  refused: null,
  forgetRefusal: () => {},
  onCancel: () => {},
  onReopen: () => {},
};

/** What the tile of the agent on a task says under its name, and how many lamps it has. */
function tileOf(over: Parameters<typeof pageAgent>[1]) {
  const agents = [pageAgent(wireId("agent", 1), over)];
  const { texts, element } = page(readTask({ holders: [holderRow(1)] }), { agents });
  const tile = [...texts(".task-agent-says"), element.querySelectorAll(".task-agent .lamp").length];
  unmount();
  return tile;
}

/** How a brief that is a table of so many rows shows. */
const tableOf = (rows: number) => {
  const brief = `|a|\n|-|\n${"|b|\n".repeat(rows)}`;
  const { element, section } = page(readTask({ card: { brief } }));
  const isAsWritten = section("What was asked for").says[0] === brief;
  return { tables: element.querySelectorAll("table").length, isAsWritten };
};

describe("TaskPage", () => {
  it("draws a brief, a finish note and a note as Markdown, each line its own and HTML as text", () => {
    const text = "# Goal\nOne\ntwo **now**\n\n<b>x</b>";
    const { element } = page(
      readTask({
        card: { brief: text, note: `${text} 2`, state: "done" },
        notes: [noteRow(1, { text: `${text} 3` })],
      }),
    );
    const drawn = [...element.querySelectorAll(".md")].map((e) =>
      e.innerHTML.replaceAll(/ (?:id|tabindex)="[^"]*"/g, ""),
    );
    const html =
      '<h3 data-level="1">Goal</h3><p>One<br>two <strong>now</strong></p>' +
      "<p>&lt;b&gt;x&lt;/b&gt;";
    expect(drawn).toEqual([`${html} 2</p>`, `${html}</p>`, `${html} 3</p>`]);
  });

  it("draws a table, and shows one that is too much to draw as it is written", () => {
    expect([tableOf(2), tableOf(30_000)]).toEqual([
      { tables: 1, isAsWritten: false },
      { tables: 0, isAsWritten: true },
    ]);
  });

  it("leads from a text to a file of the task's folder, and to a heading of the same text", () => {
    const text = "# To do\n\n[plan](plan.md), [gone](gone.md), [up](#to-do)";
    const files = listed("plan.md");
    const { element } = page(
      readTask({ card: { shortId: "LK-214", brief: text }, notes: [noteRow(1, { text })] }),
      { files },
    );
    const links = [...element.querySelectorAll(".md a")].map((a) => a.getAttribute("href"));
    expect(links).toEqual(["/notebook/tasks/LK-214/plan.md", "/notebook/tasks/LK-214/plan.md"]);
    act(() => element.querySelector<HTMLElement>(".task-note .md-link")?.click());
    expect(document.activeElement).toBe(element.querySelector(".task-note h3"));
  });

  it("folds the long brief of the next task, though the one before was opened", async () => {
    vi.spyOn(Element.prototype, "scrollHeight", "get").mockReturnValue(900);
    const { element, render } = mount();
    const isOpen = (n: number) => {
      render(
        createElement(TaskPage, {
          task: readTask({ card: { id: wireId("task", n) } }),
          size: "large",
          now: NOW,
        }),
      );
      return element.querySelector(".task-fold[data-open]") !== null;
    };
    isOpen(1);
    await press("Show all of it");
    expect([isOpen(1), isOpen(2)]).toEqual([true, false]);
  });

  it("reads a picture of the task's folder once, however many of its texts show it", async () => {
    const text = "![the page](files/page.png)";
    const files = listed("files/page.png", "files/other.png");
    const { fake } = page(
      readTask({
        card: { brief: text, note: `Done. ${text}`, state: "done" },
        notes: [noteRow(1, { text: `See ${text}` })],
      }),
      { files },
    );
    await settle();
    expect(filesRead(fake)).toEqual(["/v1/files/tasks/LK-214/files/page.png"]);
  });

  it("lists its folder's own files and folders closed, opens in the reader, and leaves the count out where there may be more", async () => {
    const takeRoom = treeRoom();
    try {
      const list = [fileAt("plan.md"), fileAt("files/a b.png", { bytes: 217_000 })];
      const files = { status: "ready", data: { files: list, more: true } } as const;
      const { section, texts, element } = page(readTask({ card: { shortId: "LK-214" } }), {
        files,
      });
      await settle();
      expect(section("Files")).toEqual({
        says: [],
        links: [["plan.md2.1 KB · 1h", "/notebook/tasks/LK-214/plan.md"]],
      });
      expect(texts(".task-part-head").at(-1)).toBe("Files");
      expect(
        [...element.querySelectorAll(".page-tree-name")].map((one) => one.textContent),
      ).toEqual(["files", "plan.md"]);
      expect(texts(".page-tree-aside")).toEqual(["2.1 KB · 1h"]);
    } finally {
      takeRoom();
    }
  });

  it("leaves out links, subtasks, files, a project and waits where there are none", () => {
    const files = { status: "ready" as const, data: { files: [], more: false } };
    const { order, texts } = page(readTask(), { files });
    expect([order(), texts("dt")]).toEqual([
      [
        ["The task", "Sync conflicts resolve without a reload", "What was asked for", "Notes"],
        ["About the task", "About it", "Agent"],
      ],
      ["Made"],
    ]);
  });

  it("puts what is beside the text on a large window under it on any other, in the order it is seen", () => {
    const task = readTask({
      card: { title: "Sync", state: "done", project: "lark" },
      links: [linkRow(1)],
      past: [pastRow(1, "task_finished")],
      subtasks: [subtaskRow(2)],
      notes: [noteRow(1)],
    });
    const files = {
      status: "ready" as const,
      data: { files: [fileAt("plan.md")], more: false },
    };
    const middle = ["How it ended", "Links"];
    const text = ["What was asked for", "Subtasks"];
    expect(page(task, { files }).order()).toEqual([
      ["The task", "Sync", ...middle, ...text, "Notes"],
      ["About the task", "About it", "Agent", "Files"],
    ]);
    for (const size of ["compact", "medium", "expanded"] as const) {
      expect(page(task, { files, size }).order()).toEqual([
        ["The task", "Sync", "lark · made 2h ago", ...middle, "Agent", ...text, "Files", "Notes"],
      ]);
    }
  });

  it("goes to its files once they are drawn, where it was opened at them, and only the once", async () => {
    const went = vi.spyOn(Element.prototype, "scrollIntoView").mockImplementation(() => undefined);
    const initial = listed("plan.md");
    const { element, render } = mount(levelsOfFiles(initial));
    const files = listed("plan.md");
    const draw = async (over: Partial<TaskPageProps>) => {
      render(createElement(TaskPage, { task: readTask(), size: "large", now: NOW, ...over }));
      await settle();
    };
    const seen = () => [
      went.mock.calls.length,
      document.activeElement?.closest("section")?.querySelector("h2")?.textContent,
    ];
    await draw({ files });
    const unasked = seen();
    await draw({ at: "files", files: { status: "reading" } });
    const reading = seen();
    await draw({ at: "files", files });
    const drawn = seen();
    element.querySelector("a")?.focus();
    await draw({ at: "files", files: listed("plan.md", "notes.md") });
    expect([unasked, reading, drawn, seen()]).toEqual([
      [0, undefined],
      [0, undefined],
      [1, "Files"],
      [1, undefined],
    ]);
  });

  it("says why its files can't be listed, over those listed before", async () => {
    const takeRoom = treeRoom();
    try {
      const data = { files: [fileAt("plan.md")], more: false };
      const files = { status: "failed", message: "no answer", data } as const;
      const { section } = page(readTask(), { files });
      await settle();
      expect(section("Files")).toEqual({
        says: ["Couldn't list the task's files: no answer"],
        links: [["plan.md2.1 KB · 1h", "/notebook/tasks/LK-214/plan.md"]],
      });
    } finally {
      takeRoom();
    }
  });

  it("says where a brief, a finish note or a listed note is cut", () => {
    const { texts } = page(
      readTask({
        card: { state: "done", briefCut: true, note: "Merged.", noteCut: true },
        notes: [noteRow(1, { textCut: true }), noteRow(2)],
      }),
    );
    expect(texts(".task-cut")).toEqual([
      "Cut here: the note is longer than this page can show.",
      "Cut here: the brief is longer than this page can show.",
      "Cut here: the note is longer than this page can show.",
    ]);
  });

  it("moves focus to the task's own pane as its menu goes with focus in it, and leaves it elsewhere", () => {
    const { element, render } = mount();
    const draw = (commands?: TaskPageProps["commands"]) =>
      render(createElement(TaskPage, { task: readTask(), size: "large", now: NOW, commands }));
    const focus = (selector: string) =>
      act(() => element.querySelector<HTMLElement>(selector)?.focus());
    draw(COMMANDS);
    focus("[aria-label=More]");
    draw();
    expect(document.activeElement?.getAttribute("aria-label")).toBe("The task");
    draw(COMMANDS);
    focus(".bz-way-back");
    draw();
    expect(document.activeElement?.textContent).toBe("Tasks");
  });

  it("has the column beside the text as wide as its edge is moved, and as at first on a double click", () => {
    const { tell, drawn, says } = edged(1100);
    const seen = [says(), drawn()];
    tell(key("keydown"));
    tell(key("keyup"));
    seen.push(says(), drawn());
    tell(new MouseEvent("dblclick", { bubbles: true }));
    expect([...seen, says(), drawn()]).toEqual([
      ["280", "340", "620"],
      "340px",
      ["280", "356", "620"],
      "356px",
      ["280", "340", "620"],
      "340px",
    ]);
    unmount();
    // All is in one column there.
    page(readTask(), { size: "expanded" });
    expect(document.querySelector("[role=separator]")).toBeNull();
  });

  it("cuts a width kept from a wider window to what leaves the text its own", () => {
    const { says, fake } = edged(900);
    act(() => fake.stores.panels.sizeTask(700));
    expect([says(), fake.stores.panels.current().widths.task]).toEqual([
      ["280", "420", "420"],
      700,
    ]);
  });

  it("leads back to the tasks and up to its parent, by its short id and title or what it has", () => {
    const parentTaskId = wireId("task", 9);
    expect([
      bar({}),
      bar({ parentTaskId, parentShortId: "LK-207", parentTitle: "Two windows" }),
      bar({ parentTaskId, parentTitle: "Two windows" }),
      bar({ parentTaskId }),
    ]).toEqual([
      [[], ["/tasks"]],
      [["/Part of LK-207 Two windows"], ["/tasks", "/tasks/LK-207"]],
      [["/Part of Two windows"], ["/tasks", taskPath(9)]],
      [["/Part of its parent task"], ["/tasks", taskPath(9)]],
    ]);
  });

  it("says its project, when it was made and what it waits for, but not once it has ended", () => {
    const waiting = {
      waitsOn: [
        waitRow(3, { shortId: "LK-216", title: "Say which won", stands: "held" }),
        waitRow(4),
      ],
      waitsOnCount: 5,
    };
    const open = readTask({ ...waiting, card: { project: "lark" } });
    const done = readTask({ ...waiting, card: { project: "lark", state: "done" } });
    expect([
      page(open).texts(".task-facts > :is(dt, dd)"),
      page(open, { size: "compact" }).texts(".task-facts-line"),
      page(done).texts("dt"),
      page(done, { size: "compact" }).texts(".task-facts-line"),
    ]).toEqual([
      [
        "Project",
        "lark",
        "Made",
        "2h ago",
        "Waits on",
        "LK-216 Say which won In progressTask 4 Availableand 3 more",
      ],
      ["lark · made 2h ago", "Waits on LK-216 Say which won In progressTask 4 Availableand 3 more"],
      ["Project", "Made"],
      ["lark · made 2h ago"],
    ]);
  });

  it("names it and its subtasks by their short ids, and by none where one has none", () => {
    const { texts, section } = page(
      readTask({
        card: {
          shortId: "LK-214",
          title: "Sync",
        },
        subtasks: [subtaskRow(2, { shortId: "LK-215" }), subtaskRow(3)],
      }),
    );
    expect([
      texts("h1"),
      texts(".task-id"),
      texts(".task-line-id"),
      section("Subtasks").links,
    ]).toEqual([
      ["LK-214 Sync"],
      ["LK-214"],
      ["LK-215"],
      [
        ["LK-215 Task 2, available", "/tasks/LK-215"],
        ["Task 3, available", taskPath(3)],
      ],
    ]);
  });

  it("says where an open task and each of its open subtasks stand, and how an ended one ended", () => {
    const stands = ["held", "available", "put_off", null] as const;
    const said = stands.map((each) => {
      const { texts } = page(readTask({ card: { stands: each } }));
      const chips = texts(".task-page-title .status-chip");
      unmount();
      return chips;
    });
    const subtasks = [
      ...stands.map((each, n) => subtaskRow(n + 2, { stands: each })),
      subtaskRow(6, { state: "done", stands: null }),
    ];
    expect([said, page(readTask({ subtasks })).texts(".task-word")]).toEqual([
      [["In progress"], ["Available"], ["Put off"], []],
      ["In progress", "Available", "Put off", "Done"],
    ]);
  });

  it("says who finished an ended task, when, its note, and who was on it", () => {
    const { texts, section } = page(
      readTask({
        card: {
          state: "done",
          note: "Merged.",
          finishedAt: ago(120),
          finishedBy: { agentId: wireId("agent", 1) },
        },
        past: [pastRow(1, "task_finished"), pastRow(2, "unassigned")],
        pastCount: 4,
      }),
    );
    expect([texts(".task-result p"), section("Agent").says, texts("h2")]).toEqual([
      ["Finished 2m ago", "Merged."],
      ["Before", "Only the latest 1 of 3 earlier agents are shown."],
      ["What was asked for", "Agent"],
    ]);
    expect(section("Agent").links).toEqual([
      ["agent lark-1, worker, needs you", agentPath(1)],
      ["An agent that isn't listed, worker, taken off", agentPath(2)],
    ]);
  });

  it("says who finished or cancelled a task, you or an agent, and only when where that isn't known", () => {
    const you = { agentId: null };
    const ends = [
      { state: "done", finishedBy: you, finishedAt: ago(120) },
      { state: "cancelled", finishedBy: { agentId: wireId("agent", 1) }, finishedAt: ago(0) },
      { state: "cancelled", finishedBy: you, finishedAt: null },
      { state: "done", finishedBy: null, finishedAt: ago(120) },
    ] as const;
    const past = [pastRow(2, "task_finished")];
    const said = ends.map((card) => {
      const { texts } = page(readTask({ card, past }));
      const result = texts(".task-result p");
      unmount();
      return result;
    });
    expect(said).toEqual([
      ["Finished 2m ago by you"],
      ["Cancelled just now by agent @lark-1"],
      ["Cancelled by you"],
      ["Finished 2m ago"],
    ]);
  });

  it("copies its short id, and has nothing to copy where it has none", async () => {
    const { element, host } = page(readTask({ card: { shortId: "LK-214" } }));
    const copy = () => element.querySelector<HTMLElement>("[aria-label='Copy LK-214']");
    await act(async () => copy()?.click());
    expect([host.copied, document.body.textContent]).toEqual([
      ["LK-214"],
      expect.stringContaining("Copied LK-214."),
    ]);
    unmount();
    expect(page(readTask()).texts(".task-page-id")).toEqual([]);
  });

  it("links to each agent on it, by its name, role and state, and to one the fleet doesn't list", () => {
    const { section } = page(readTask({ holders: [holderRow(1), holderRow(2, "reviewer")] }));
    expect(section("Agents").links).toEqual([
      ["agent lark-1, worker, needs you", agentPath(1)],
      ["An agent that isn't listed, reviewer", agentPath(2)],
    ]);
  });

  it("says of the agent on it what it does, for how long and in what role, or that it has closed", () => {
    expect([
      tileOf({}),
      tileOf({ needsYou: true, stateChangedAt: ago(180) }),
      tileOf({ activity: "idle", stateChangedAt: ago(0) }),
      tileOf({ state: "closed" }),
    ]).toEqual([
      ["working for 12m · worker", 1],
      ["needs you for 3m · worker", 1],
      ["idle · worker", 1],
      ["closed · worker", 0],
    ]);
  });

  it("shows both of two agents on it at once, and one before them as a line", () => {
    const { section, texts } = page(
      readTask({
        holders: [holderRow(1), holderRow(2, "reviewer")],
        past: [pastRow(3, "agent_closed")],
      }),
      { agents: [LARK], names: namesOf([endedAgent(3)], 2) },
    );
    expect([section("Agents").links.map(([name]) => name), texts(".task-earlier")]).toEqual([
      [
        "agent lark-1, worker, needs you",
        "An agent that isn't listed, reviewer",
        "agent LK-3 (000003), worker, closed",
      ],
      ["@LK-3 (000003)worker, closed"],
    ]);
  });

  it("names an agent that has ended wherever it is said, and says how it ended", () => {
    const by = { agentId: wireId("agent", 2) };
    const { section, texts } = page(
      readTask({
        card: { state: "done", finishedAt: ago(120), finishedBy: by },
        past: [
          pastRow(5, "task_finished"),
          pastRow(3, "agent_closed"),
          pastRow(4, "agent_closed"),
          { ...pastRow(3, null), id: "asgn_9", preset: null },
        ],
        notes: [noteRow(1, { ...by, preset: "worker" }), noteRow(2, by)],
      }),
      {
        agents: [LARK],
        names: namesOf([endedAgent(2), endedAgent(3), endedAgent(4, "failed"), endedAgent(5)]),
      },
    );
    expect([texts(".task-result p"), texts(".task-note-who"), texts(".task-line-says")]).toEqual([
      ["Finished 2m ago by agent @LK-2 (000002), closed"],
      ["agent @LK-2 (000002) worker, closed", "agent @LK-2 (000002) closed"],
      ["worker, closed", "worker, failed to start", "closed"],
    ]);
    expect(section("Agent").links[0]).toEqual([
      "agent LK-5 (000005), worker, closed",
      agentPath(5),
    ]);
  });

  it("leaves the project a nameless agent is called by as it is written", () => {
    const nameless = { ...endedAgent(2), label: "atlas (000002)" };
    const around = { agents: [LARK], names: namesOf([nameless]) };
    const { section } = page(readTask({ past: [pastRow(2, "completed")] }), around);
    expect(section("Agent").links[0]?.[0]).toBe(
      "atlas (000002), worker, finished its part, closed",
    );
  });

  it("says a note's author isn't recorded where Bazhen has no agent for it, and leads nowhere", () => {
    const { section, texts } = page(
      readTask({ notes: [2, 1, 9].map((n) => noteRow(n, { agentId: wireId("agent", n) })) }),
    );
    expect([texts(".task-note-who"), section("Notes").links]).toEqual([
      ["Author not recorded", "agent @lark-1", "an agent"],
      [
        ["agent @lark-1", agentPath(1)],
        ["an agent", agentPath(9)],
      ],
    ]);
  });

  it("doesn't say an agent isn't listed while the fleet can't be read", () => {
    const { section } = page(readTask({ holders: [holderRow(1)] }), {});
    expect(section("Agent").links).toEqual([["An agent, worker", agentPath(1)]]);
  });

  it("says who was on it before, why each left, and how many more there were", () => {
    const { section, texts } = page(
      readTask({ past: [pastRow(1, "completed"), pastRow(2, null)], pastCount: 5 }),
    );
    expect(section("Agent")).toEqual({
      says: ["No one is on it.", "Before", "Only the latest 2 of 5 earlier agents are shown."],
      links: [
        ["agent lark-1, worker, finished its part", agentPath(1)],
        ["An agent that isn't listed, worker", agentPath(2)],
      ],
    });
    expect(texts(".task-line-says")).toEqual(["worker, finished its part", "worker"]);
  });

  it("says no preset of an agent that has none, on it now or before", () => {
    const past = [
      { ...pastRow(2, "completed"), preset: null },
      { ...pastRow(3, null), preset: null },
    ];
    const { section, texts } = page(readTask({ holders: [holderRow(1, null)], past }));
    expect([
      section("Agent").links.map(([name]) => name),
      texts(".task-agent-says"),
      texts(".task-line-says"),
    ]).toEqual([
      [
        "agent lark-1, needs you",
        "An agent that isn't listed, finished its part",
        "An agent that isn't listed",
      ],
      ["needs you for 12m"],
      ["finished its part"],
    ]);
  });

  it("lists its subtasks, each a link with its state as a word beside it", () => {
    const subtasks = [subtaskRow(2), subtaskRow(3, { state: "cancelled" })];
    const { section, texts } = page(readTask({ subtasks }));
    expect([section("Subtasks").links, texts(".task-line > .task-word")]).toEqual([
      [
        ["Task 2, available", taskPath(2)],
        ["Task 3, cancelled", taskPath(3)],
      ],
      ["Available", "Cancelled"],
    ]);
  });

  it("lists eight subtasks, and all at a press, which goes on at the ninth", async () => {
    const few = [2, 3, 4, 5, 6, 7, 8, 9].map((n) => subtaskRow(n));
    const whole = page(readTask({ subtasks: few })).texts(".task-subtask, button");
    expect(whole.length).toBe(8);
    unmount();
    const { texts } = page(readTask({ subtasks: [...few, subtaskRow(10), subtaskRow(11)] }));
    const first = texts(".task-subtask").length;
    await press("Show all 10");
    expect([first, texts(".task-subtask").length, document.activeElement?.textContent]).toEqual([
      8,
      10,
      "Task 10",
    ]);
    expect(texts("button")).toEqual([]);
  });

  it("counts all its subtasks and those of them that are done, shown or not", () => {
    const subtasks = [
      subtaskRow(2, { state: "done", stands: null }),
      subtaskRow(3),
      subtaskRow(4, { state: "cancelled", stands: null }),
    ];
    const heads = [{}, { subtaskCount: 40, subtaskDoneCount: 26 }].map((counts) =>
      page(readTask({ subtasks, ...counts }))
        .texts(".task-part-head")
        .find((head) => head.startsWith("Subtasks")),
    );
    expect(heads).toEqual(["Subtasks1 of 3 done", "Subtasks26 of 40 done"]);
  });

  it("links to each address in a new tab, by its name where it has one, with all its labels", () => {
    const { element, section } = page(
      readTask({
        links: [
          linkRow(1, {
            name: "#1",
            labels: [
              { text: "CI failing", tone: "danger" },
              { text: "p1", tone: "neutral" },
            ],
          }),
          linkRow(2, { labels: [{ text: "merged", tone: "positive" }] }),
          linkRow(3),
        ],
      }),
    );
    expect(section("Links").links).toEqual([
      ["#1", address(1)],
      [shown(2), address(2)],
      [shown(3), address(3)],
    ]);
    const rows = [...element.querySelectorAll(".task-row")];
    expect(
      rows.map((row) => [
        row.querySelector("a")?.target,
        row.querySelector("a")?.rel,
        [...row.querySelectorAll(".status-chip")].map((chip) => [
          chip.getAttribute("data-tone"),
          chip.textContent,
        ]),
        row.querySelector(".task-outside-address")?.textContent,
      ]),
    ).toEqual([
      [
        "_blank",
        "noopener noreferrer",
        [
          ["danger", "CI failing"],
          ["neutral", "p1"],
        ],
        shown(1),
      ],
      ["_blank", "noopener noreferrer", [["positive", "merged"]], undefined],
      ["_blank", "noopener noreferrer", [], undefined],
    ]);
  });

  it("says how many links there are where the page has no room for them all", () => {
    const links = [linkRow(3), linkRow(2)];
    const said = [2, 50].map(
      (linkCount) => page(readTask({ links, linkCount })).section("Links").says,
    );
    expect(said).toEqual([[], ["Only the first 2 of 50 links are shown."]]);
  });

  it("says when a link was last read once the script no longer answers for it", () => {
    const { texts } = page(readTask({ links: [linkRow(1, { notReadSince: ago(20 * 60) })] }));
    expect(texts(".task-outside-read")).toEqual(["Last read 20m ago"]);
  });

  it("says who wrote each note, in what role, which hands it over, and how long ago", () => {
    const { texts } = page(
      readTask({
        notes: [
          noteRow(1, { agentId: LARK.id, preset: "worker", text: "Over to you." }),
          noteRow(2),
        ],
      }),
    );
    expect([texts(".task-note-who"), texts(".task-age"), texts(".task-note .md")]).toEqual([
      ["agent @lark-1 worker", "You"],
      ["1m", "2m"],
      ["Over to you.", "Note 2"],
    ]);
  });

  it("says how many a list cut short is of", () => {
    const { section } = page(
      readTask({
        holders: [holderRow(1)],
        holderCount: 21,
        subtasks: [subtaskRow(2)],
        subtaskCount: 40,
        notes: [noteRow(1), noteRow(2)],
        noteCount: 3,
      }),
    );
    expect(["Agents", "Subtasks", "Notes"].map((title) => section(title).says.at(-1))).toEqual([
      "Only the first 1 of 21 agents on it are shown.",
      "Only the first 1 of 40 subtasks are shown.",
      "Only the newest 2 of 3 notes are shown.",
    ]);
  });
});
