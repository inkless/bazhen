// @vitest-environment happy-dom
import { act, createElement } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, describe, expect, it } from "vitest";
import { wireId } from "../../subjects/subjects.fixture.ts";
import { NOW, ago } from "../fleet/fleet.fixture.ts";
import { fileAt } from "../task-files/task-files.fixture.ts";
import { TaskPage, type TaskPageProps } from "./TaskPage.tsx";
import {
  holderRow,
  linkRow,
  noteRow,
  pageAgent,
  pastRow,
  readTask,
  subtaskRow,
} from "./tasks.fixture.ts";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

let unmount = () => {};
afterEach(() => unmount());

const LARK = pageAgent(wireId("agent", 1), { label: "@lark-1", needsYou: true });

function page(
  task: TaskPageProps["task"],
  { agents, files }: Pick<TaskPageProps, "agents" | "files"> = { agents: [LARK] },
) {
  const element = document.createElement("div");
  document.body.append(element);
  const root = createRoot(element);
  act(() =>
    root.render(createElement(TaskPage, { task, agents, ...(files && { files }), now: NOW })),
  );
  unmount = () => {
    act(() => root.unmount());
    element.remove();
  };
  const texts = (selector: string) =>
    [...element.querySelectorAll(selector)].map((e) => e.textContent ?? "");
  /** The section headed `title`: each line said in it, and where its links go, by name. */
  const section = (title: string) => {
    const found = [...element.querySelectorAll(".task-section")].find(
      (e) => e.querySelector("h2")?.textContent === title,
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
  return { element, texts, section };
}

const agentPath = (n: number) => `/agents/${wireId("agent", n)}`;
const address = (n: number) => linkRow(n).address;
const taskPath = (n: number) => `/tasks/${wireId("task", n)}`;

describe("TaskPage", () => {
  it("shows a brief as it was written, its markup as text", () => {
    const brief = "First.\n\n<b>Then</b> **this**.";
    const { section, element } = page(readTask({ card: { brief } }));
    expect(section("What you asked for").says).toEqual([brief]);
    expect(element.querySelector("b")).toBeNull();
  });

  it("lists the files in its folder, each opening in the reader, and says there may be more", () => {
    const list = [fileAt("plan.md"), fileAt("files/a b.png", { bytes: 217_000 })];
    const files = { status: "ready", data: { files: list, more: true } } as const;
    const { section, texts } = page(readTask({ card: { shortId: "LK-214" } }), { files });
    expect(section("Files")).toEqual({
      says: ["There may be more files than these."],
      links: [
        ["plan.md", "/tasks/LK-214/files/plan.md"],
        ["files/a b.png", "/tasks/LK-214/files/files/a%20b.png"],
      ],
    });
    expect(texts(".file-facts")).toEqual(["2.1 KB1h", "212 KB1h"]);
  });

  it("says an open task has no files yet, and nothing of files on an ended one without", () => {
    const files = { status: "ready" as const, data: { files: [], more: false } };
    expect(page(readTask(), { files }).section("Files").says).toEqual(["No files yet."]);
    unmount();
    expect(page(readTask({ card: { state: "done" } }), { files }).texts("h2")).not.toContain(
      "Files",
    );
  });

  it("says why its files can't be listed, over those listed before", () => {
    const data = { files: [fileAt("plan.md")], more: false };
    const files = { status: "failed", message: "no answer", data } as const;
    const { says, links } = page(readTask(), { files }).section("Files");
    expect([says, links.length]).toEqual([["Can't list the task's files: no answer"], 1]);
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

  it("says whose it is, what it is part of and when it was made, not again when it ended", () => {
    const { texts, element } = page(
      readTask({
        card: {
          state: "done",
          ownerAgentId: LARK.id,
          parentTaskId: wireId("task", 9),
          finishedAt: ago(0),
        },
      }),
    );
    expect(texts(".task-facts li")).toEqual([
      "Owned by agent @lark-1",
      "Part of its parent task",
      "Made 2h ago",
    ]);
    expect(element.querySelector(`.task-facts a[href="${taskPath(9)}"]`)).not.toBeNull();
  });

  it("names it, its parent and its subtasks by their short ids, and by none where one has none", () => {
    const { texts, section } = page(
      readTask({
        card: {
          shortId: "LK-214",
          title: "Sync",
          parentTaskId: wireId("task", 9),
          parentShortId: "LK-207",
        },
        subtasks: [subtaskRow(2, { shortId: "LK-215" }), subtaskRow(3)],
      }),
    );
    expect([
      texts("h1"),
      texts("h1 .task-id"),
      texts(".task-facts a"),
      texts(".task-row-id"),
      section("Subtasks").links,
    ]).toEqual([
      ["LK-214 Sync"],
      ["LK-214"],
      ["LK-207"],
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
      const chips = texts(".task-board-head .status-chip");
      unmount();
      return chips;
    });
    const subtasks = [
      ...stands.map((each, n) => subtaskRow(n + 2, { stands: each })),
      subtaskRow(6, { state: "done", stands: null }),
    ];
    expect([said, page(readTask({ subtasks })).texts(".task-rows .status-chip")]).toEqual([
      [["In progress"], ["Available"], ["Backlog"], []],
      ["In progress", "Available", "Backlog", "Done"],
    ]);
  });

  it("starts an ended task with who was on it to the end, when, its note and who left before", () => {
    const { texts, element } = page(
      readTask({
        card: { state: "done", note: "Merged.", finishedAt: ago(120) },
        past: [pastRow(1, "task_finished"), pastRow(2, "unassigned")],
        pastCount: 4,
      }),
    );
    expect([texts(".task-result p"), texts("h2")]).toEqual([
      [
        "Doneagent @lark-1, 2m ago",
        "Merged.",
        "Before: an agent that isn't listed (worker, taken off) and 2 more",
      ],
      ["What you asked for"],
    ]);
    expect(element.querySelector(`.task-result a[href="${agentPath(1)}"]`)).not.toBeNull();
  });

  it("names only who ended it last, where it was opened again before", () => {
    const { texts } = page(
      readTask({
        card: { state: "done", finishedAt: ago(120) },
        past: [pastRow(1, "task_finished"), { ...pastRow(1, "task_finished"), id: "earlier" }],
      }),
    );
    expect(texts(".task-result p")).toEqual([
      "Doneagent @lark-1, 2m ago",
      "Before: agent @lark-1 (worker, on it to the end)",
    ]);
  });

  it("says only when a task ended that no one was on, and asks for by whom it was made", () => {
    const { texts } = page(
      readTask({ card: { state: "cancelled", finishedAt: ago(0), ownerAgentId: LARK.id } }),
    );
    expect([texts(".task-result p"), texts("h2")]).toEqual([
      ["Cancelledjust now"],
      ["What was asked for"],
    ]);
  });

  it("links to each agent on it, by its name, role and state, and to one the fleet doesn't list", () => {
    const { section } = page(readTask({ holders: [holderRow(1), holderRow(2, "reviewer")] }));
    expect(section("Agents").links).toEqual([
      ["agent lark-1, worker, needs you", agentPath(1)],
      ["An agent that isn't listed, reviewer", agentPath(2)],
    ]);
  });

  it("doesn't say an agent isn't listed while the fleet can't be read", () => {
    const { section } = page(readTask({ holders: [holderRow(1)] }), {});
    expect(section("Agents").links).toEqual([["An agent, worker", agentPath(1)]]);
  });

  it("says who was on it before, why each left, and how many more there were", () => {
    const { section } = page(
      readTask({ past: [pastRow(1, "completed"), pastRow(2, null)], pastCount: 5 }),
    );
    expect(section("Agents").says).toEqual([
      "No one is on it.",
      "Before: agent @lark-1 (worker, finished its part), an agent that isn't listed (worker) and 3 more",
    ]);
  });

  it("lists its subtasks with their states, each a link, and no section where it has none", () => {
    const subtasks = [subtaskRow(2), subtaskRow(3, { state: "cancelled" })];
    expect(page(readTask({ subtasks })).section("Subtasks").links).toEqual([
      ["Task 2, available", taskPath(2)],
      ["Task 3, cancelled", taskPath(3)],
    ]);
    unmount();
    const asked = [null, wireId("agent", 1)].map((ownerAgentId) =>
      page(readTask({ card: { ownerAgentId } })).texts("h2"),
    );
    expect(asked).toEqual([
      ["What you asked for", "Agents", "Notes"],
      ["What was asked for", "Agents", "Notes"],
    ]);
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
      [address(2), address(2)],
      [address(3), address(3)],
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
        row.querySelector(".task-row-says")?.textContent,
      ]),
    ).toEqual([
      [
        "_blank",
        "noopener noreferrer",
        [
          ["danger", "CI failing"],
          ["neutral", "p1"],
        ],
        address(1),
      ],
      ["_blank", "noopener noreferrer", [["positive", "merged"]], undefined],
      ["_blank", "noopener noreferrer", [], undefined],
    ]);
  });

  it("says when a link was last read once the script no longer answers for it", () => {
    const { element } = page(
      readTask({ links: [linkRow(1, { name: "#1", notReadSince: ago(20 * 60) })] }),
    );
    expect(element.querySelector(".task-row-says")?.textContent).toBe(
      `Last read 20m ago · ${address(1)}`,
    );
  });

  it("says who wrote each note, in what role, which hands it over, and how long ago", () => {
    const { texts } = page(
      readTask({
        notes: [
          noteRow(1, { agentId: LARK.id, role: "worker", text: "Over\nto you." }),
          noteRow(2),
        ],
      }),
    );
    expect([texts(".task-note-head"), texts(".task-note .task-text")]).toEqual([
      ["agent @lark-1worker1m", "You2m"],
      ["Over\nto you.", "Note 2"],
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
      "Only the oldest 1 of 40 subtasks are shown.",
      "Only the newest 2 of 3 notes are shown.",
    ]);
  });
});
