// @vitest-environment happy-dom
import { act, createElement, use } from "react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { SeekContext } from "../../shell/go-to/seek.ts";
import { ProjectsProvider } from "../../shell/project.tsx";
import { scrollPaneIn } from "../../shell/ScrollPane.tsx";
import { type Groups, type Listed, projectsBody, rowsBody } from "../../shell/projects.fixture.ts";
import { NOW } from "../../subjects/notebook.fixture.ts";
import { OPENED, openedLast } from "../../subjects/notebook-opened.fixture.ts";
import type { OpenedFile } from "../../subjects/notebook-opened.ts";
import { answerOf, foundFile, foundTask, lineIn } from "../../subjects/search.fixture.ts";
import type { Search } from "../../subjects/search.ts";
import { listing, on, type WrittenAt } from "../../subjects/written.fixture.ts";
import { treeRoom } from "@bazhen/web-ui/page-tree.fixture.ts";
import type { SizeClass } from "../../shell/Shell.tsx";
import { asksLevel, fileRow, levelsOf, shelfOf } from "../../subjects/notebook-level.fixture.ts";
import { wireId } from "../../subjects/subjects.fixture.ts";
import { fakeSight } from "../list/list-end.fixture.ts";
import { mounted } from "../needs-you/needs.fixture.ts";
import { pressKey, searching, typedNow, typeIn } from "../search/search-box.fixture.ts";
import { press, settle } from "../tasks/forms.fixture.ts";
import { NotebookChoicesProvider } from "./choices.tsx";
import { switchTo, switchedTo } from "../list/project-switch.fixture.ts";
import { NotebookScreen } from "./NotebookScreen.tsx";

const { mount, unmount } = mounted();
let sight: ReturnType<typeof fakeSight>;
let takeRoom: () => void;
beforeEach(() => {
  sight = fakeSight();
  takeRoom = treeRoom();
});
afterEach(() => {
  unmount();
  takeRoom();
  vi.unstubAllGlobals();
  window.history.replaceState(null, "", "/");
});

const PAGE = foundFile("a", "sync.html", "Which way to sync");

const FLEET: Groups = [["larkspur", [1]]];
/** The person is in no project. */
const NOWHERE: Groups = [["", [1]]];
const PROJECTS: readonly Listed[] = [
  [1, "larkspur"],
  [2, "quince"],
];

/** Twelve tasks, last written on three days. */
const WRITTEN: readonly WrittenAt[] = [
  ...[1, 2, 3, 4, 5].map((n): WrittenAt => [n, on(26, 11, 10 - n)]),
  ...[6, 7, 8, 9].map((n): WrittenAt => [n, on(25, 11, 10 - n)]),
  [10, on(24, 9), { files: [{ ...PAGE, modifiedAt: on(24, 9) }], fileCount: 6 }],
  [11, on(24, 8), { project: "field-notes" }],
  [12, on(24, 7)],
];

type Given = {
  written?: readonly WrittenAt[];
  /** What the daemon answers when it is asked what was written, for what its address asks. */
  answer?: (query: Readonly<Record<string, string>>, path: string) => unknown;
  /** What a search answers for what its address asks. */
  searched?: (query: Readonly<Record<string, string>>) => Search | Error;
  /** The fleet's projects with their agents; null while they aren't read. */
  fleet?: Groups | null;
  /** The projects the person made; null while they aren't read. */
  projects?: readonly Listed[] | null;
  size?: SizeClass;
  /** What is answered for a folder. */
  levels?: (path: string) => unknown;
  /** The pages opened last, or what is answered for them. */
  opened?: readonly OpenedFile[] | ((path: string) => unknown);
};

/** What Go to has the page search for, from beside it. */
let seek: (find: string) => void;
function GoesTo() {
  seek = use(SeekContext);
  return null;
}

/** The page over what is `written`, with the person in the first project that has an agent. */
async function open({
  written = WRITTEN,
  answer = (_query, path) => listing(written)(path),
  searched = () => answerOf([]),
  fleet = FLEET,
  projects = PROJECTS,
  size = "large",
  levels = (path) => levelsOf(shelf)(path),
  opened = [],
}: Given = {}) {
  const openedOf = typeof opened === "function" ? opened : openedLast(opened);
  const page = mount((path) => {
    if (asksLevel(path)) return levels(path);
    const { pathname, searchParams } = new URL(path, "http://a");
    if (pathname !== "/v1/search") return openedOf(path);
    const query = Object.fromEntries(searchParams);
    if (query["find"] === "") return answer(query, path);
    const found = searched(query);
    return found instanceof Error ? Promise.reject(found) : found;
  });
  /** Draws the page, or what is there while a file is read. */
  const show = (isShown: boolean) =>
    page.render(
      createElement(
        ProjectsProvider,
        null,
        createElement(
          NotebookChoicesProvider,
          null,
          createElement(GoesTo),
          isShown ? createElement(NotebookScreen, { now: NOW, size }) : null,
        ),
      ),
    );
  show(true);
  if (fleet !== null) {
    act(() => page.fake.view(page.fake.subOf("agents"), projectsBody(fleet)));
    if (projects !== null) {
      act(() => page.fake.view(page.fake.subOf("work.projects"), rowsBody(projects)));
    }
  }
  await settle();
  const texts = (selector: string) =>
    [...page.element.querySelectorAll(selector)].map((e) => e.textContent);
  return { ...page, texts, show, names: () => texts("h2"), numbers: () => texts(".task-row-id") };
}

/** What is in the notebook, the folder of a project called otherwise than it. */
const SHELF = shelfOf(
  [
    "projects/lark-20a2/tasks/LK-9/plan.md",
    "projects/lark-20a2/node_modules/a.js",
    "projects/lark-20a2/playbook.md",
    "projects/quince/plan.md",
    "reading/list.md",
  ].map((path) => fileRow(path)),
  {
    "projects/lark-20a2": { project: "larkspur" },
    "projects/lark-20a2/node_modules": { kind: "leftOut" },
    "projects/lark-20a2/tasks/LK-9": {
      task: { id: wireId("task", 9), shortId: "LK-9", title: "Keep the cart" },
    },
    "projects/quince": { project: "quince" },
  },
);

let shelf = SHELF;

/** Shows the latest or the folders, by the switch of the two. */
async function showing(label: string) {
  const radios = [...document.querySelectorAll<HTMLInputElement>("[type=radio]")];
  act(() => radios.find((radio) => radio.closest("label")?.textContent === label)?.click());
  await settle();
}

/** The tree's rows, each by its name. */
const rowsOf = () =>
  [...document.querySelectorAll(".page-tree-name, .page-tree-row[data-is=note]")].map(
    (row) => row.textContent,
  );

/** Presses the row of the tree called `name`. */
async function pressRow(name: string) {
  const found = [...document.querySelectorAll<HTMLElement>(".page-tree-name")].find(
    ({ textContent }) => textContent === name,
  );
  act(() => void found?.dispatchEvent(new MouseEvent("click", { bubbles: true, detail: 0 })));
  await settle();
}

/** Picks `to` in the switch of projects, which is at `from` now. */
async function pick(from: string, to: string) {
  expect(switchedTo()).toBe(from);
  const offered = switchTo(to);
  await settle();
  return offered;
}

/** Picks `to` in the list whose button says `from`. */
async function choose(from: string, to: string) {
  await press(from);
  const items = [...document.querySelectorAll<HTMLElement>("[role=option]")];
  act(() => items.find((item) => item.textContent === to)?.click());
  await settle();
}

const SIX = [1, 2, 3, 4, 5, 6].map((n) => foundTask(n, "A size"));

/** What "wiindow size" finds in larkspur and in every project, and what has one word fewer. */
const SIZES: Readonly<Record<string, Search>> = {
  "size in larkspur": answerOf(SIX),
  "wiindow size in larkspur": answerOf([], { elsewhere: [{ project: "quince", count: 1 }] }),
  "wiindow size in undefined": answerOf([foundTask(9, "Elsewhere")]),
};

const sized: Given["searched"] = ({ find, project }) =>
  SIZES[`${find} in ${project}`] ?? answerOf([]);

describe("NotebookScreen", () => {
  it("opens in the project the person is in, at what was written last", async () => {
    const asked: unknown[] = [];
    const { names, numbers, texts } = await open({
      answer: ({ project }, path) => {
        asked.push(project);
        return listing(WRITTEN)(path);
      },
    });
    expect(names()).toEqual(["Written today", "Written yesterday"]);
    expect(numbers()).toEqual([1, 2, 3, 4, 5, 6, 7, 8].map((n) => `LK-${n}`));
    // Yesterday has one more than is drawn.
    expect(texts(".list-section-count")).toEqual(["5", "4"]);
    expect(texts(".task-row-age").slice(0, 2)).toEqual(["11:09", "11:08"]);
    expect(new Set(asked)).toEqual(new Set(["larkspur"]));
  });

  it("asks for what is in no project where the person is in none", async () => {
    const asked: unknown[] = [];
    await open({
      fleet: [["", [1]]],
      projects: ["none"],
      answer: ({ project }) => {
        asked.push(project);
        return answerOf([]);
      },
    });
    expect(asked).toEqual([""]);
  });

  it("goes on to every day as its end comes near, and back to the latest", async () => {
    const { names, numbers, texts } = await open();
    await press("Everything written, by day");
    expect(names()).toEqual(["Today", "Yesterday", "Thursday 24 December"]);
    expect(texts(".list-section-count")).toEqual(["5", "4"]);
    await sight.reachEnds();
    await settle();
    expect(numbers().slice(9)).toEqual(["LK-10", "LK-11", "LK-12"]);
    expect(texts(".list-section-count")).toEqual(["5", "4", "3"]);
    expect(sight.ends.size).toBe(0);
    expect(texts(".written-page")).toEqual(["HTMLWhich way to sync"]);
    await press("Latest");
    expect(names()).toEqual(["Written today", "Written yesterday"]);
    expect(numbers()).toHaveLength(8);
    await press("Everything written, by day");
    expect(numbers()).toHaveLength(12);
  });

  it("asks for the kind and the time picked, of the days and of a search", async () => {
    const asked: Readonly<Record<string, string>>[] = [];
    const answer = (query: Readonly<Record<string, string>>) => {
      asked.push(query);
      return answerOf([]);
    };
    const { texts } = await open({ answer, searched: answer });
    await choose("Kind: Everything", "Pictures");
    await choose("Time: Any time", "Yesterday");
    const narrowed = { project: "larkspur", kind: "picture", since: on(25), before: on(26) };
    expect(asked.at(-1)).toEqual({ ...narrowed, find: "" });
    expect(texts(".empty-state-title")).toEqual(["Nothing written fits that."]);
    await typeIn("map");
    expect(asked).toContainEqual({ ...narrowed, find: "map" });
  });

  it("leads out of a kind and a time that hide every result", async () => {
    const { texts } = await open({
      searched: ({ kind }) => answerOf([foundTask(1, "Found")].filter(() => kind === undefined)),
    });
    await choose("Kind: Everything", "Pictures");
    await choose("Time: Any time", "Today");
    await typeIn("found");
    await settle();
    expect(texts(".search-results > p:not([aria-live])")).toEqual([
      "Nothing of that kind from that time has “found”, in larkspur or any other project. 1 of any kind and time",
    ]);
    await press("1 of any kind and time");
    await searching();
    expect(texts(".task-row-title")).toEqual(["Found"]);
    expect(texts(".list-page-choices button")).toEqual(["Kind: Everything", "Time: Any time"]);
  });

  it("searches in every project, kind and time for what Go to was asked for", async () => {
    const asked: unknown[] = [];
    const searched = (query: unknown) => {
      asked.push(query);
      return answerOf([foundTask(1, "The mail")]);
    };
    const { show, texts } = await open({ searched });
    await choose("Kind: Everything", "Pictures");
    show(false);
    act(() => seek("the mail"));
    show(true);
    await searching();
    expect([typedNow(), asked]).toEqual(["the mail", [{ find: "the mail" }]]);
    expect(texts(".list-page-choices button")).toEqual(["Kind: Everything", "Time: Any time"]);
  });

  it("reads what was written again as the person comes back to it", async () => {
    let written: readonly WrittenAt[] = [[1, on(26, 9)]];
    const { numbers } = await open({ answer: (_query, path) => listing(written)(path) });
    written = [...written, [2, on(26, 10)]];
    act(() => void document.dispatchEvent(new Event("visibilitychange")));
    await settle();
    expect(numbers()).toEqual(["LK-2", "LK-1"]);
  });

  it("shows its title alone until it knows which project the person is in", async () => {
    for (const unread of [{ fleet: null }, { projects: null }]) {
      const { names, texts } = await open(unread);
      expect([texts("h1"), names(), texts(".empty-state-title")]).toEqual([["Notebook"], [], []]);
      expect(document.querySelector("input")).toBeNull();
      unmount();
    }
  });

  it("offers the projects of what it read too, and names each row's in the list of all", async () => {
    const { texts } = await open({ written: [[10, on(26, 8), { project: "field-notes" }]] });
    const offered = await pick("larkspur", "All projects");
    expect(offered).toEqual(["All projects", "larkspur", "quince", "No project", "field-notes"]);
    expect(texts(".task-row-under")).toEqual(["field-notes · 1 other file"]);
  });

  it("searches in the project picked, and shows what was written again once the box is empty", async () => {
    const { names, texts } = await open({
      searched: ({ find, project }) =>
        answerOf([foundTask(1, `${find} in ${project}`, "text", lineIn(1, "plan.md", "The plan"))]),
    });
    await typeIn("plan");
    expect(names()).toEqual(["In the text"]);
    expect(texts(".task-row-title")).toEqual(["plan in larkspur"]);
    await pick("larkspur", "No project");
    await typeIn("plan ");
    expect(texts(".task-row-title")).toEqual(["plan in "]);
    await typeIn("");
    expect(names()).toEqual(["Written today", "Written yesterday"]);
  });

  it("searches for the file whose page's address is pasted", async () => {
    const { texts } = await open({
      searched: ({ find }) => answerOf([foundTask(1, String(find))]),
    });
    await typeIn(
      `${window.location.origin}/notebook/projects/larkspur/tasks/LK-1/the%20plan.md#end`,
    );
    expect(texts(".task-row-title")).toEqual(["projects/larkspur/tasks/LK-1/the plan.md"]);
  });

  it("searches though the notebook can't be listed", async () => {
    const { texts } = await open({
      answer: () => Promise.reject(new Error("the daemon doesn't answer")),
      searched: () => answerOf([foundTask(1, "Found")]),
    });
    await typeIn("found");
    expect(texts(".task-row-title")).toEqual(["Found"]);
    expect(texts(".error-state-message")).toEqual([]);
  });

  it("goes on to every project, and to what has one word fewer", async () => {
    const { texts } = await open({
      searched: sized,
    });
    await typeIn("wiindow size");
    await settle();
    expect(texts("h2")).toEqual(["Without “wiindow”"]);
    await press("1 in other projects");
    await searching();
    expect([switchedTo(), texts(".task-row-title")]).toEqual(["All projects", ["Elsewhere"]]);
    await pick("All projects", "larkspur");
    await typeIn("wiindow size ");
    await settle();
    await press("All 6 for “size”");
    await searching();
    expect(typedNow()).toBe("size");
    expect(texts(".task-row-title").length).toBe(6);
  });

  it("offers every project something is written in, whatever the list is narrowed to", async () => {
    const answer = vi.fn<() => Search>(() => answerOf([]));
    answer.mockReturnValueOnce(answerOf([], { elsewhere: [{ project: "gone", count: 1 }] }));
    const { texts } = await open({ answer, fleet: NOWHERE, projects: [] });
    expect(texts(".mark-page")).toEqual(["Nothing is written outside a project yet."]);
    await choose("Kind: Everything", "Pictures");
    expect(answer).toHaveBeenCalledTimes(2);
    expect(await pick("No project", "gone")).toEqual(["All projects", "No project", "gone"]);
  });

  it("says when nothing is written", async () => {
    const { texts } = await open({ written: [] });
    expect(texts(".mark-page")).toEqual(["Nothing is written in larkspur yet."]);
  });

  it("says when the notebook was too large to list whole", async () => {
    const { texts } = await open({
      answer: (_query, path) => listing([[1, on(26)]], { more: true })(path),
    });
    expect(texts(".list-page-body > p")).toEqual([
      "The notebook is too large to list whole, so some files may be missing here.",
    ]);
  });

  it("says why the notebook can't be listed, and not that nothing is written", async () => {
    const { texts } = await open({
      answer: () => Promise.reject(new Error("the daemon doesn't answer")),
    });
    expect(document.body.textContent).toContain(
      "Couldn't list the notebook: the daemon doesn't answer",
    );
    expect(texts(".empty-state-title")).toEqual([]);
  });

  it("keeps the project picked, the words typed and what was found while a file is read", async () => {
    let asked = 0;
    const { show, texts } = await open({
      searched: ({ project }) => answerOf([foundTask(1, `${project} ${(asked += 1)}`)]),
    });
    await pick("larkspur", "quince");
    await typeIn("map");
    show(false);
    expect(texts(".task-row-title")).toEqual([]);
    show(true);
    expect(texts(".task-row-title")).toEqual(["quince 1"]);
    await settle();
    expect(typedNow()).toBe("map");
    expect(switchedTo()).toBe("quince");
  });

  it("leads by the arrows from its box to what was found, and back", async () => {
    await open({
      searched: () => answerOf([foundTask(1, "One"), foundTask(2, "Two")]),
    });
    await typeIn("map");
    expect([pressKey("ArrowDown", true), pressKey("ArrowDown"), pressKey("ArrowUp")]).toEqual([
      "One",
      "Two",
      "One",
    ]);
    expect(pressKey("ArrowUp")).toBe("the box");
  });

  it("shows the project's folders in place of the latest, a folder opening where it is", async () => {
    const { names } = await open();
    await showing("Folders");
    expect([names(), rowsOf()]).toEqual([[], ["tasks", "node_modules", "playbook.md"]]);
    await pressRow("tasks");
    expect(rowsOf()).toEqual(["tasks", "LK-9 Keep the cart", "node_modules", "playbook.md"]);
    await showing("Latest");
    expect([names().length, rowsOf()]).toEqual([2, []]);
  });

  it("keeps for each project what it shows and what is open in it, over leaving the page", async () => {
    const { show } = await open();
    await showing("Folders");
    await pressRow("tasks");
    await pick("larkspur", "All projects");
    expect(rowsOf()).toEqual([]);
    await showing("Folders");
    expect(rowsOf()).toEqual(["larkspur", "quince", "reading"]);
    show(false);
    show(true);
    await settle();
    await pick("All projects", "larkspur");
    expect(rowsOf()).toEqual(["tasks", "LK-9 Keep the cart", "node_modules", "playbook.md"]);
  });

  it("shows what is in no project, without the projects", async () => {
    await open({ fleet: NOWHERE });
    await showing("Folders");
    expect(rowsOf()).toEqual(["reading"]);
  });

  it("gives the list for a kind or a time or a word, and the tree back as it was without them", async () => {
    const { numbers, texts } = await open({
      searched: () => answerOf([foundTask(9, "A size")]),
    });
    await showing("Folders");
    await pressRow("tasks");
    const tree = rowsOf();
    await choose("Kind: Everything", "Pictures");
    expect([rowsOf(), numbers().length > 0]).toEqual([[], true]);
    await choose("Kind: Pictures", "Everything");
    expect(rowsOf()).toEqual(tree);
    await typeIn("size");
    expect([rowsOf(), texts(".task-row-title")]).toEqual([[], ["A size"]]);
    await typeIn("");
    expect(rowsOf()).toEqual(tree);
  });

  it("brings the tree back at its place without the kind or the word", async () => {
    const { element } = await open({
      searched: () => answerOf([foundTask(9, "A size")]),
    });
    await showing("Folders");
    const pane = scrollPaneIn(element);
    const scrollTo = (top: number) => {
      act(() => {
        pane?.scrollTo(0, top);
        pane?.dispatchEvent(new Event("scroll"));
      });
    };
    scrollTo(900);
    await typeIn("size");
    scrollTo(0);
    await typeIn("");
    expect(pane?.scrollTop).toBe(900);
    await choose("Kind: Everything", "Pictures");
    scrollTo(0);
    await choose("Kind: Pictures", "Everything");
    expect(pane?.scrollTop).toBe(900);
  });

  it("draws the tree once all that was open in it is read, so no row moves under a pointer", async () => {
    const late = new Map<string, Promise<void>>();
    const holdUp = (at: string) => {
      const { promise, resolve } = Promise.withResolvers<void>();
      late.set(`/v1/notebook-level?at=${encodeURIComponent(at)}`, promise);
      return async () => {
        resolve();
        await settle();
      };
    };
    const readProjects = holdUp("projects");
    await open({
      levels: async (path) => {
        await late.get(path);
        return levelsOf(shelf)(path);
      },
    });
    await pick("larkspur", "All projects");
    await showing("Folders");
    // What stands below the projects is read already.
    expect(rowsOf()).toEqual([]);
    await readProjects();
    expect(rowsOf()).toEqual(["larkspur", "quince", "reading"]);

    const readQuince = holdUp("projects/quince");
    await pressRow("quince");
    expect(rowsOf()).toContain("Loading");
    await showing("Latest");
    await showing("Folders");
    expect(rowsOf()).toEqual([]);
    await readQuince();
    expect(rowsOf()).toEqual(["larkspur", "quince", "plan.md", "reading"]);
  });

  it("offers to list the folders again where it couldn't", async () => {
    const { element, fake } = await open({
      levels: () => Promise.reject(new Error("the disk is gone")),
    });
    await showing("Folders");
    expect(element.querySelector(".error-state")?.textContent).toBe(
      "Couldn't list the notebook: the disk is goneRetry",
    );
    const before = fake.sent.length;
    await press("Retry");
    expect(fake.sent.slice(before)).toMatchObject([
      { path: "/v1/notebook-level?at=projects" },
      { path: "/v1/notebook-level?at=projects%2Flarkspur" },
    ]);
  });

  it("goes to a file's page by its row", async () => {
    await open();
    await showing("Folders");
    await pressRow("playbook.md");
    expect(window.location.pathname).toBe("/notebook/projects/lark-20a2/playbook.md");
  });

  it("closes a folder that is gone, so it is closed if it comes back", async () => {
    const { fake } = await open();
    await showing("Folders");
    await pressRow("tasks");
    const { "projects/lark-20a2/tasks": _, ...rest } = SHELF;
    shelf = rest;
    act(() => fake.up());
    await settle();
    shelf = SHELF;
    act(() => fake.up());
    await settle();
    expect(rowsOf()).toEqual(["tasks", "node_modules", "playbook.md"]);
  });

  it("lists one folder at a time on a phone, each with a page of its own", async () => {
    const { texts, element } = await open({ size: "compact" });
    await showing("Folders");
    expect(texts(".folder-row > span")).toEqual([
      "tasks",
      "node_modulesnot shown",
      "playbook.md2.1 KB · 3h",
    ]);
    expect(
      [...element.querySelectorAll("a.folder-row")].map((row) => row.getAttribute("href")),
    ).toEqual(["/notebook/projects/lark-20a2/tasks/", "/notebook/projects/lark-20a2/playbook.md"]);
  });

  it("has the pages opened last over the latest, each a way back to it", async () => {
    const { names, texts, element } = await open({ opened: OPENED });
    expect(names()).toEqual(["Opened last", "Written today", "Written yesterday"]);
    expect(texts(".opened-last .task-row").slice(0, 3)).toEqual([
      "Say what the sync is waiting forLK-1038 · plan.md4m ago",
      "How work is done on Larkspurlarkspur · playbook.md52m ago",
      "Four ways to say it waitsLK-1038 · pages/waiting/index.html1h ago",
    ]);
    expect(element.querySelector(".opened-last a")?.getAttribute("href")).toBe(
      "/notebook/projects/larkspur/tasks/LK-1038/plan.md",
    );
  });

  it("has those opened last in the project picked", async () => {
    const { texts } = await open({ opened: OPENED });
    const count = () => texts(".opened-last .task-row").length;
    expect(count()).toBe(4);
    await pick("larkspur", "All projects");
    expect(count()).toBe(5);
    await pick("All projects", "quince");
    expect(count()).toBe(0);
  });

  it("says nothing of them where nothing was opened, or they can't be read", async () => {
    for (const opened of [[], () => Promise.reject(new Error("the disk is gone"))]) {
      const { names } = await open({ opened });
      expect(names()).toEqual(["Written today", "Written yesterday"]);
      unmount();
    }
  });

  it("draws what was written once they are read, so no row moves under a pointer", async () => {
    const { promise, resolve } = Promise.withResolvers<void>();
    const { names } = await open({
      opened: async (path) => {
        await promise;
        return openedLast(OPENED)(path);
      },
    });
    expect(names()).toEqual([]);
    resolve();
    await settle();
    expect(names()).toEqual(["Opened last", "Written today", "Written yesterday"]);
  });

  it("puts them aside for a kind, a time, a word and every day, and has them back after", async () => {
    const { names } = await open({ opened: OPENED });
    const isThere = () => names().includes("Opened last");
    const seen: boolean[] = [];
    const look = () => void seen.push(isThere());
    await choose("Kind: Everything", "Pictures");
    look();
    await choose("Kind: Pictures", "Everything");
    look();
    await choose("Time: Any time", "Today");
    look();
    await choose("Time: Today", "Any time");
    look();
    await typeIn("size");
    look();
    await typeIn("");
    look();
    await press("Everything written, by day");
    look();
    await press("Latest");
    look();
    expect(seen).toEqual([false, true, false, true, false, true, false, true]);
  });

  it("forgets them all by Clear, and leaves focus on the page", async () => {
    const { names, element, fake } = await open({ opened: OPENED });
    const clear = element.querySelector<HTMLElement>(".opened-last button");
    act(() => clear?.focus());
    act(() => clear?.click());
    await settle();
    expect(names()).toEqual(["Written today", "Written yesterday"]);
    expect(fake.sent.at(-1)).toMatchObject({ type: "act", path: "/v1/notebook-opened/clear" });
    expect(document.activeElement).toBe(scrollPaneIn(element));
  });

  it("says why they couldn't be cleared, and keeps them", async () => {
    const { element, texts } = await open({
      opened: openedLast(OPENED, "the disk is full"),
    });
    act(() => element.querySelector<HTMLElement>(".opened-last button")?.click());
    await settle();
    expect(texts(".opened-last [role=alert]")).toEqual(["Couldn't clear it: the disk is full"]);
    expect(texts(".opened-last .task-row")).toHaveLength(4);
  });

  it("has them over the folders only while the cursor is in its empty box, and leads there by the arrows", async () => {
    const { names, element } = await open({ opened: OPENED });
    await showing("Folders");
    const isThere = () => names().includes("Opened last");
    expect(isThere()).toBe(false);
    act(() => element.querySelector<HTMLElement>("[type=search]")?.focus());
    expect(pressKey("ArrowDown", true)).toBe("Say what the sync is waiting for");
    expect(isThere()).toBe(true);
    expect(pressKey("ArrowUp")).toBe("the box");
    expect(isThere()).toBe(true);
    act(() => element.querySelector<HTMLElement>(".page-tree-row")?.focus());
    expect(isThere()).toBe(false);
  });

  it("has the folders back at their place once they go", async () => {
    const { element } = await open({ opened: OPENED });
    await showing("Folders");
    const pane = scrollPaneIn(element);
    act(() => {
      pane?.scrollTo(0, 900);
      pane?.dispatchEvent(new Event("scroll"));
    });
    const box = element.querySelector<HTMLElement>("[type=search]");
    act(() => box?.focus());
    expect(pane?.scrollTop).toBe(0);
    act(() => box?.blur());
    expect(pane?.scrollTop).toBe(900);
  });

  it("has the cursor back in the box once they are cleared over the folders", async () => {
    const { names, element } = await open({ opened: OPENED });
    await showing("Folders");
    act(() => element.querySelector<HTMLElement>("[type=search]")?.focus());
    const clear = element.querySelector<HTMLElement>(".opened-last button");
    act(() => clear?.focus());
    act(() => clear?.click());
    await settle();
    expect(names()).toEqual([]);
    expect(document.activeElement).toBe(element.querySelector("[type=search]"));
  });

  it("says when there is no folder either", async () => {
    await open({ fleet: [["gone", [1]]], projects: [[1, "gone"]] });
    await showing("Folders");
    expect(document.querySelector(".mark-page-title")?.textContent).toBe(
      "Nothing is written in gone yet.",
    );
  });
});
