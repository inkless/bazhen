// @vitest-environment happy-dom
import { act, createElement } from "react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { framed } from "../../shell/frame.fixture.ts";
import { FrameContext } from "../../shell/frame.ts";
import { navigate } from "../../shell/router.tsx";
import type { FolderFile } from "../../subjects/task-files.ts";
import { wireId } from "../../subjects/subjects.fixture.ts";
import { NOW, ago, fleetBody, wireAgent } from "../fleet/fleet.fixture.ts";
import { mounted } from "../needs-you/needs.fixture.ts";
import { fileAt, holding, pinning } from "../task-files/task-files.fixture.ts";
import { settle } from "../tasks/forms.fixture.ts";
import { sized, stacked } from "../tasks/sizes.fixture.ts";
import {
  endedAgent,
  holderRow,
  linkRow,
  namesBody,
  noteRow,
  pastRow,
  readTask,
  subtaskRow,
  taskBody,
  waitRow,
} from "../tasks/tasks.fixture.ts";
import { AgentTask } from "./AgentTask.tsx";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const { mount, unmount } = mounted();
afterEach(() => {
  unmount();
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
  window.history.replaceState(null, "", "/");
});

const HELD = { taskId: wireId("task", 1), shortId: "LK-214", title: "Sync" };
const PAGE = "/tasks/LK-214";
const AGENT = `/agents/${wireId("agent", 2)}`;
/** The agent's address with the task's plan open. */
const PLAN = `${AGENT}/files/tasks/LK-214/plan.md`;

type Over = NonNullable<Parameters<typeof readTask>[0]>;

type Around = {
  /** What answers each read, in place of `files`, `texts` and `more`. */
  answer?: (path: string) => unknown;
  files?: readonly FolderFile[];
  texts?: Readonly<Record<string, string>>;
  more?: boolean;
  isOn?: boolean;
  /** Whether the daemon has the task to give. */
  isRead?: boolean;
};

/** The task as `over` makes it, over a line of the agent's own, once all of it is read. */
async function inShort(over: Over = {}, around: Around = {}) {
  const { files = [], texts, more, isOn = true, isRead = true } = around;
  const page = mount(around.answer ?? holding(files, texts, more));
  const below = createElement("p", { className: "below" }, "The agent");
  const frame = framed();
  const details = createElement(
    AgentTask,
    { agentId: wireId("agent", 2), held: HELD, isOn, size: "large", now: NOW },
    below,
  );
  page.render(createElement(FrameContext, { value: frame.ways }, details));
  const subOf = (view: string) =>
    page.fake.sent.flatMap((s) => (s.type === "open" && s.view === view ? [s.sub] : []))[0] ?? 0;
  const task = readTask({ ...over, card: { shortId: "LK-214", title: "Sync", ...over.card } });
  act(() => page.fake.view(subOf("agents"), fleetBody([wireAgent(1), wireAgent(2)])));
  const sub = subOf("work.task");
  act(() => (isRead ? page.fake.view(sub, taskBody(task)) : page.fake.gone(sub, "unavailable")));
  await settle();
  const texted = (selector: string) =>
    [...page.element.querySelectorAll(selector)].map((e) => e.textContent);
  const links = (selector: string) =>
    [...page.element.querySelectorAll(`${selector} a`)].map((a) => [
      a.textContent,
      a.getAttribute("href"),
    ]);
  const link = (name: string) =>
    [...page.element.querySelectorAll("a")].find((a) => a.textContent === name);
  const follow = async (name: string) => {
    const found = link(name);
    found?.focus();
    act(() => found?.click());
    await settle();
  };
  return { ...page, subOf, texted, links, link, follow, dropped: frame.dropped };
}

const hour = (path: string, hours: number) => fileAt(path, { modifiedAt: ago(3600 * hours) });

/** Files last written to in another order than their names'. */
const SIX = [
  hour("a.md", 3),
  hour("b.md", 1),
  hour("c.md", 6),
  hour("d.md", 2),
  hour("e.md", 5),
  hour("f.md", 4),
];

describe("AgentTask", () => {
  it("lists the five files written to last, the newest first, and leads to the rest in the notebook", async () => {
    const { texted, links } = await inShort({}, { files: SIX });
    expect(texted(".task-line .task-row-title")).toEqual(["b.md", "d.md", "a.md", "f.md", "e.md"]);
    expect(links(".task-part-head")).toEqual([["All 6 files", "/notebook/tasks/LK-214/b.md"]]);
  });

  it("lists the task's pinned files over the five written to last", async () => {
    const files = [...SIX, hour("plan.md", 9)];
    const { texted } = await inShort({}, { answer: pinning(files, ["plan.md"]) });
    expect(texted(".task-line .task-row-title")).toEqual([
      "plan.md",
      "b.md",
      "d.md",
      "a.md",
      "f.md",
      "e.md",
    ]);
  });

  it("counts files that are all listed, and doesn't count a list that may not be whole", async () => {
    const files = SIX.slice(0, 3);
    const whole = await inShort({}, { files });
    const heads = [whole.texted(".task-part-head").at(-1)];
    unmount();
    const cut = await inShort({}, { files, more: true });
    heads.push(cut.texted(".task-part-head").at(-1));
    expect(heads).toEqual(["Files3", "FilesAll files"]);
  });

  it("shows two notes, five links and five subtasks, those still open first, and leads to the rest", async () => {
    const { texted, links } = await inShort({
      links: [1, 2, 3, 4, 5, 6].map((n) => linkRow(n, { name: `#${n}` })),
      linkCount: 24,
      notes: [1, 2, 3].map((n) => noteRow(n)),
      subtasks: [
        ...[3, 4, 5, 6, 7].map((n) => subtaskRow(n)),
        subtaskRow(2, { state: "done", stands: null }),
      ],
    });
    expect(texted(".task-note .md")).toEqual(["Note 1", "Note 2"]);
    expect(texted(".task-outside .task-row-title")).toEqual(["#1", "#2", "#3", "#4", "#5"]);
    expect(texted(".task-line .task-row-title")).toEqual([3, 4, 5, 6, 7].map((n) => `Task ${n}`));
    expect([...texted("[aria-label=Links] > a"), ...links(".task-part-head")]).toEqual([
      "All 24 links",
      ["All 6 subtasks", PAGE],
      ["All 3 notes", PAGE],
    ]);
  });

  it("has the parts in the order of the task's page, without the agent and the facts known here", async () => {
    const { texted } = await inShort(
      {
        card: { project: "lark" },
        links: [linkRow(1)],
        holders: [holderRow(2)],
        subtasks: [subtaskRow(2)],
        waitsOn: [waitRow(3)],
        notes: [noteRow(1)],
      },
      { files: SIX.slice(0, 1) },
    );
    expect(texted("h3, .task-facts-line, .task-outside-says, h4")).toEqual([
      "LK-214 Sync",
      "Waits on Task 3 Available",
      linkRow(1).address.replace("https://", ""),
      "What was asked for",
      "Subtasks",
      "Files",
      "Notes",
    ]);
  });

  it("doesn't say who finished the task where it was the agent itself", async () => {
    const { texted } = await inShort(
      {
        card: {
          state: "done",
          stands: null,
          note: "Merged.",
          finishedBy: { agentId: wireId("agent", 2) },
          finishedAt: ago(120),
        },
        past: [pastRow(2, "task_finished")],
      },
      { isOn: false },
    );
    expect(texted(".task-result")).toEqual(["Finished 2m agoMerged."]);
  });

  it("shows three lines of a link's labels, and the rest in place at a press until the next", async () => {
    stacked(".task-outside-label");
    const labels = Array.from({ length: 10 }, (_, n) => ({
      text: `p${n}`,
      tone: "neutral" as const,
    }));
    const few = linkRow(2, { name: "#2", labels: labels.slice(0, 3) });
    const { element } = await inShort({ links: [linkRow(1, { name: "#1", labels }), few] });
    const shown = () => ({
      labels: [...element.querySelectorAll(".task-outside")].map(
        (row) => row.querySelectorAll(".task-outside-label:not([hidden])").length,
      ),
      says: [...element.querySelectorAll(".task-outside button")].map((button) => [
        button.textContent,
        button.getAttribute("aria-expanded"),
      ]),
    });
    const press = () =>
      act(() => element.querySelector<HTMLElement>(".task-outside button")?.click());
    const folded = { labels: [3, 3], says: [["+7 more labels of #1", "false"]] };
    const seen = [shown()];
    press();
    seen.push(shown());
    press();
    seen.push(shown());
    expect(seen).toEqual([
      folded,
      { labels: [10, 3], says: [["Show less of #1", "true"]] },
      folded,
    ]);
  });

  it("leads to the task's page from a text only where it is cut", async () => {
    const heights = { text: 60 };
    const resized = sized(
      () => heights.text,
      () => 60,
    );
    const { links } = await inShort({ notes: [noteRow(1)] });
    const before = links(".task-part-head");
    heights.text = 61;
    resized();
    expect([before, links(".task-part-head")]).toEqual([
      [],
      [
        ["Show all", PAGE],
        ["Show all", PAGE],
      ],
    ]);
  });

  it("says how a finished task ended, and nothing of the agent's part", async () => {
    const { texted } = await inShort(
      {
        card: {
          state: "done",
          stands: null,
          note: "Merged.",
          finishedBy: { agentId: wireId("agent", 1) },
          finishedAt: ago(120),
        },
        past: [pastRow(1, "task_finished")],
      },
      { isOn: false },
    );
    expect(texted(".task-result")).toEqual(["Finished 2m ago by agent @lark-1Merged."]);
  });

  it.each([
    ["the one on it now", [holderRow(2)], "agent @lark-2 is on it now."],
    [
      "how many more are",
      [holderRow(2), holderRow(3), holderRow(4)],
      "agent @lark-2 and 2 more are on it now.",
    ],
    ["one the fleet doesn't list", [holderRow(9)], "Another agent is on it now."],
    ["that no one is", [], "No one is on it now."],
  ])(
    "says the agent's part is finished where the task goes on, and %s",
    async (_, holders, said) => {
      const { texted } = await inShort({ holders }, { isOn: false });
      expect(texted(".task-result")).toEqual([`This agent's part is finished. ${said}`]);
    },
  );

  it("names an agent that has closed since it wrote a note", async () => {
    const note = noteRow(1, { agentId: wireId("agent", 7), preset: "worker" });
    const { fake, subOf, texted } = await inShort({ notes: [note] });
    act(() => fake.view(subOf("agent_names"), namesBody(endedAgent(7))));
    expect(texted(".task-note-who")).toEqual(["agent @LK-7 (000007) worker, closed"]);
  });

  it("says nothing of its part being finished while the agent is on it", async () => {
    const { texted } = await inShort({ holders: [holderRow(1)] });
    expect(texted(".task-result")).toEqual([]);
  });

  it("opens a file in its own place, and goes back to where the person was", async () => {
    const files = [fileAt("plan.md")];
    const page = await inShort({}, { files, texts: { "plan.md": "Step one" } });
    const { element, texted, follow, link } = page;
    const below = element.querySelector<HTMLElement>(".below");
    await follow("plan.md");
    expect([texted(".reader-title, h1").length > 0, texted(".md").includes("Step one")]).toEqual([
      true,
      true,
    ]);
    expect([below?.closest("[hidden]") !== null, window.location.pathname]).toEqual([true, PLAN]);
    expect(document.activeElement?.closest(".agent-file")).not.toBeNull();
    await follow("Back");
    expect(window.location.pathname).toBe(AGENT);
    expect([element.querySelector(".agent-file"), below?.closest("[hidden]")]).toEqual([
      null,
      null,
    ]);
    expect(document.activeElement).toBe(link("plan.md"));
  });

  it("goes back from a file to the one whose link opened it, and from there to Details", async () => {
    const files = [fileAt("plan.md"), fileAt("shot.txt")];
    const texts = { "plan.md": "See [the shot](shot.txt).", "shot.txt": "A shot" };
    const page = await inShort({}, { files, texts });
    await page.follow("plan.md");
    await page.follow("the shot");
    const back = page.link("Back to plan.md")?.getAttribute("href");
    await page.follow("Back to plan.md");
    const first = window.location.pathname;
    await page.follow("Back");
    expect([back, first, window.location.pathname]).toEqual([PLAN, PLAN, AGENT]);
  });

  it("says in Details' own place that the open file is gone, and leads back, or to the notebook", async () => {
    const files = [fileAt("plan.md")];
    const page = await inShort({}, { files, texts: { "plan.md": "Step one" } });
    await page.follow("plan.md");
    files.pop();
    act(() => void document.dispatchEvent(new Event("visibilitychange")));
    await settle();
    expect(page.texted(".agent-file .empty-state-title")).toEqual([
      "This agent has no such file now.",
    ]);
    expect(page.links(".agent-file")).toEqual([
      ["Back to the agent", AGENT],
      ["Look in the notebook", "/notebook/tasks/LK-214/plan.md"],
    ]);
    // What a whole page says takes Details, and this with them, off the frame.
    expect([page.dropped(), window.location.pathname]).toEqual([0, PLAN]);
    await page.follow("Back to the agent");
    expect(page.element.querySelector(".agent-file")).toBeNull();
  });

  it("goes to the reader's own page from an open file, and to the task's from Details", async () => {
    const page = await inShort({}, { files: [fileAt("plan.md")], texts: { "plan.md": "Step" } });
    await page.follow("plan.md");
    await page.follow("Open in the notebook");
    const large = window.location.pathname;
    // As its page's Back does.
    act(() => navigate({ name: "agent", id: wireId("agent", 2), file: "tasks/LK-214/plan.md" }));
    await page.follow("Back");
    await page.follow("Open the task");
    expect([large, window.location.pathname]).toEqual(["/notebook/tasks/LK-214/plan.md", PAGE]);
  });

  it("leads from a page that asks to decide something to its answers in the notebook", async () => {
    const texts = {
      "ask.html": '<p data-decision="Which?"><b data-option="A"></b><b data-option="B"></b>',
      "plain.html": "<p>Which?</p>",
    };
    const files = [fileAt("ask.html"), fileAt("plain.html")];
    const page = await inShort({}, { files, texts });
    const { pageLayout } = page.fake.stores;
    const wayFrom = async (name: string) => {
      pageLayout.showAnswers(false);
      await page.follow(name);
      const said = page.texted(".agent-file .reader-title .task-link").join();
      await page.follow(said);
      const { pathname } = window.location;
      act(() => navigate({ name: "agent", id: wireId("agent", 2) }));
      return [said, pathname, pageLayout.current().answers];
    };
    expect([await wayFrom("plain.html"), await wayFrom("ask.html")]).toEqual([
      ["Open in the notebook", "/notebook/tasks/LK-214/plain.html", false],
      ["Answer in the notebook", "/notebook/tasks/LK-214/ask.html", true],
    ]);
  });

  it("still leads to the task, and has the agent below, where the task can't be read", async () => {
    const { texted } = await inShort({}, { isRead: false });
    expect(texted("h3, [role=alert], a, .below")).toEqual([
      "Open the task",
      "LK-214 Sync",
      "Couldn't read the task: the daemon can't build this view now",
      "The agent",
    ]);
  });
});
