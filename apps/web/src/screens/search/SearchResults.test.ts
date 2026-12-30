// @vitest-environment happy-dom
import { act, createElement } from "react";
import { type Root, createRoot } from "react-dom/client";
import { afterEach, describe, expect, it, vi } from "vitest";
import { NOW } from "../../subjects/notebook.fixture.ts";
import {
  answerOf,
  foundTask,
  lineIn,
  MAILBOX,
  MERMAID,
  namedFile,
  namedFolder,
  namedTask,
  PLANS,
  RELOAD,
} from "../../subjects/search.fixture.ts";
import type { Fewer, HeldSearch, Search, Searching, Sought } from "../../subjects/search.ts";
import { button, isOff, press } from "../tasks/forms.fixture.ts";
import { SearchResults, type SearchResultsProps } from "./SearchResults.tsx";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const roots: Root[] = [];
afterEach(() => {
  vi.useRealTimers();
  for (const root of roots.splice(0)) act(() => root.unmount());
  document.body.replaceChildren();
});

const saidIn = (found: Search, sought: Sought) => open(found, { sought }).said();

type Given = Partial<Searching> & {
  sought?: Sought;
  fewer?: readonly Fewer[];
  wider?: number;
  opened?: Partial<Pick<HeldSearch, "isAllNames" | "called">>;
};

const IN_LARKSPUR: Sought = { find: "reload button", project: "larkspur" };

function open(
  found: Search,
  { sought = IN_LARKSPUR, fewer, wider, opened, ...searching }: Given = {},
) {
  const onSeek = vi.fn<SearchResultsProps["onSeek"]>();
  const element = document.createElement("div");
  document.body.append(element);
  const root = createRoot(element);
  roots.push(root);
  const drawn: Searching = {
    held: {
      sought,
      found,
      at: NOW,
      turn: 0,
      isReadOn: false,
      isAllNames: false,
      called: new Map(),
      ...opened,
    },
    isSearching: false,
    failure: null,
    again: vi.fn<() => void>(),
    readMore: undefined,
    moreNames: vi.fn<() => void>(),
    moreCalled: vi.fn<(name: string) => void>(),
    ...searching,
  };
  const draw = (now: Searching) =>
    act(() =>
      root.render(
        createElement(SearchResults, {
          searching: now,
          fewer: fewer ?? null,
          wider: wider ?? null,
          now: NOW,
          onSeek,
        }),
      ),
    );
  draw(drawn);
  /** Draws it again with more of the names. */
  const redraw = (more: Given["opened"]) =>
    draw({ ...drawn, held: drawn.held && { ...drawn.held, ...more } });
  const texts = (selector: string) =>
    [...element.querySelectorAll(selector)].map((e) => e.textContent);
  return {
    element,
    redraw,
    texts,
    onSeek,
    said: () => texts(".search-results > p:not([aria-live])"),
  };
}

/** Where the name with the focus is. */
const at = () => document.activeElement?.closest("li")?.querySelector(".search-where")?.textContent;

const sizes = (count: number) =>
  answerOf(Array.from({ length: count }, (_, n) => foundTask(n + 1, "A size")));

describe("SearchResults", () => {
  it("puts what is called so over what says so, each a list of its own", () => {
    const { element, texts, said } = open(answerOf(RELOAD, { names: [...MAILBOX] }), {
      sought: { find: "mailbox", project: "larkspur" },
    });
    // A browser takes each word there as an id.
    const labels = [...element.querySelectorAll("section")]
      .flatMap((section) => String(section.getAttribute("aria-labelledby")).split(" "))
      .map((id) => document.getElementById(id));
    expect(labels.map((label) => label?.textContent)).toEqual(texts("h2"));
    expect(texts(".list-section-head")).toEqual(["Names5", "In the text5"]);
    expect(said()).toEqual(["5 names, and 5 tasks and folders whose text has it."]);
    expect(texts(".task-row-title")).toEqual([
      "old-mailbox",
      "The fold test sees an extra mailbox",
      "Mailbox keeps a closed agent's timers",
      "One configuration",
      "A build mismatch says reload",
      "The brief says it",
      "research",
      "The words apart",
    ]);
  });

  it("shows three names until all are asked for, and four where the first stands for others", async () => {
    const moreNames = vi.fn<() => void>();
    const found = answerOf([], { names: [...MAILBOX] });
    open(found, { moreNames });
    await press("All 5 names");
    expect(moreNames).toHaveBeenCalledOnce();
    act(() => roots.pop()?.unmount());
    const all = open(found, { opened: { isAllNames: true } });
    expect(all.texts(".task-row-title")).toHaveLength(5);
    expect(button("All 5 names")).toBeUndefined();
    act(() => roots.pop()?.unmount());
    const plans = answerOf([], { names: [...PLANS], nameCount: 1_318, namesNext: "n" });
    expect(open(plans).texts(".task-row-title")).toHaveLength(4);
    expect(button("More names")).toBeDefined();
    act(() => roots.pop()?.unmount());
    open(plans, { opened: { isAllNames: true }, moreNames: undefined });
    expect(isOff("More names")).toBe(true);
  });

  it("shows the one name that would be left in place of a button for it", () => {
    const { texts } = open(answerOf([], { names: MAILBOX.slice(0, 4) }));
    expect(texts(".task-row-title")).toHaveLength(4);
    expect(button("All 4 names")).toBeUndefined();
    act(() => roots.pop()?.unmount());
    const plans = open(answerOf([], { names: [...PLANS], nameCount: 1_165 }));
    expect(plans.texts(".task-row-title")).toHaveLength(5);
    expect(button("More names")).toBeUndefined();
  });

  it("has the focus on the first name that comes in place of the button that asked for it", async () => {
    /** Draws what is there once the button that has the focus was pressed. */
    const pressed = async (label: string, found: Search, opened: Given["opened"]) => {
      const { redraw } = open(found);
      button(label)?.focus();
      await press(label);
      redraw(opened);
      const row = at();
      act(() => roots.pop()?.unmount());
      return row;
    };
    const all = answerOf([], { names: [...MAILBOX] });
    const fourth = open(all, { opened: { isAllNames: true } }).texts(".search-where")[3];
    act(() => roots.pop()?.unmount());
    expect(await pressed("All 5 names", all, { isAllNames: true })).toBe(fourth);
    const plans = answerOf([], { names: [...PLANS], nameCount: 1_318 });
    const names = [PLANS[0]!, namedFile("plan.md", [13, "Sort the list"])];
    const called = new Map([["plan.md", { names, next: "n" }]]);
    expect(await pressed("1,160 more are called plan.md", plans, { called })).toBe(
      "Notes · larkspur › LK-13 · Sort the list",
    );
  });

  it("stands one name for all that are called so, and has the others under it once opened", async () => {
    const moreCalled = vi.fn<(name: string) => void>();
    const found = answerOf([], { names: [...PLANS], nameCount: 1_318 });
    open(found, { moreCalled });
    await press("1,160 more are called plan.md");
    expect(moreCalled).toHaveBeenCalledWith("plan.md");
    act(() => roots.pop()?.unmount());
    const others = [
      PLANS[0]!,
      namedFile("plan.md", [12, "Keep a draft"], { below: "old" }),
      namedFile("plan.md", [13, "Sort the list"]),
    ];
    const called = new Map([["plan.md", { names: others, next: "n" }]]);
    const { texts } = open(found, { opened: { called } });
    expect(texts(".search-where").slice(0, 3)).toEqual([
      "Notes · larkspur › LK-256 · Mermaid charts in Notebook pages",
      "Notes · larkspur › LK-12 › old · Keep a draft",
      "Notes · larkspur › LK-13 · Sort the list",
    ]);
    expect(button("1,158 more are called plan.md")).toBeDefined();
    act(() => roots.pop()?.unmount());
    open(found, { opened: { called: new Map([["plan.md", { names: others, next: null }]]) } });
    expect(button("1,158 more are called plan.md")).toBeUndefined();
  });

  it("says what a name is of and where that is, and leads there", () => {
    const names = [
      namedFolder("old-mailbox", "leads/lark-lead"),
      namedFolder("one", "", { fileCount: 1, project: null, path: "tasks/one" }),
      namedTask(228, "A task"),
      namedFile("mailbox.html", [149, "How a message goes"], { below: "pages" }),
      namedFile("mailbox.png", [149, "How a message goes"]),
      namedFile("old.sh", [149, "How a message goes"], { task: null, below: "tools" }),
    ];
    const old = names[5]!.file!;
    names[5]!.file = { ...old, kept: true };
    const opened = { isAllNames: true };
    const { element, texts } = open(answerOf([], { names }), { opened });
    expect(texts(".search-where")).toEqual([
      "Folder · larkspur › leads › lark-lead · 123 files",
      "Folder · No project · 1 file",
      "Task · done",
      "Web page · larkspur › LK-149 › pages · How a message goes",
      "Picture · larkspur › LK-149 · How a message goes",
      "File · larkspur › tools · an old version",
    ]);
    const links = [...element.querySelectorAll(".task-row-title")];
    expect(links.map((link) => link.getAttribute("href")).slice(0, 4)).toEqual([
      "/notebook/projects/larkspur/leads/lark-lead/old-mailbox/",
      "/notebook/tasks/one/",
      "/tasks/LK-228",
      "/notebook/projects/larkspur/tasks/LK-149/mailbox.html",
    ]);
    const everywhere = open(answerOf([], { names }), { sought: { find: "a" }, opened });
    expect(everywhere.texts(".search-where")[2]).toBe("Task · larkspur · done");
  });

  it("says that names are only like what was typed, and searches for what they say", async () => {
    const { said, texts, onSeek } = open(answerOf([], { names: [...MERMAID] }), {
      sought: { find: "mermiad", project: "larkspur" },
    });
    expect(said()).toEqual([
      "Nothing has “mermiad”. These names are like it. Search for “mermaid”",
    ]);
    expect(texts(".list-section-head")).toEqual(["Names like “mermiad”3"]);
    expect(texts(".task-row-title mark")).toEqual(["mermaid", "Mermaid", "mermaid"]);
    await press("Search for “mermaid”");
    expect(onSeek).toHaveBeenCalledWith({ find: "mermaid" });
  });

  it("marks what a name lacks in its place, and in a title over a line one word alone", () => {
    const names = [namedFile("handoff.md", [149, "A"], { task: null, below: "leads/lark-lead" })];
    const placed = open(answerOf([], { names }), { sought: { find: "lark-lead handoff" } });
    expect(placed.texts("mark")).toEqual(["handoff", "lark-lead"]);
    const title = [
      foundTask(5, "Reload the page", "text", lineIn(5, "a.md", "to reload the page")),
    ];
    const marks = (find: string) => open(answerOf(title), { sought: { find } }).texts("mark");
    expect(marks("reload")).toEqual(["Reload", "reload"]);
    expect(marks("reload the")).toEqual(["reload the"]);
  });

  it("says that it searches once that takes long, in place of the count before", () => {
    vi.useFakeTimers();
    const elsewhere = [{ project: "quince", count: 1 }];
    const { said, texts } = open(answerOf(RELOAD, { elsewhere, leftOut: 1 }), {
      isSearching: true,
    });
    act(() => {
      vi.advanceTimersByTime(499);
    });
    expect(said()).toEqual([
      "5 tasks and folders have them in the text. 1 more in other projects",
      "1 file couldn't be looked in: too large, or Bazhen isn't allowed to read it.",
    ]);
    act(() => {
      vi.advanceTimersByTime(1);
    });
    expect(said()).toEqual(["Searching…"]);
    expect(texts(".task-row-title").length).toBe(5);
  });

  it("says the line, the file, the heading over it, where the task stands and how often", () => {
    const { texts } = open(answerOf(RELOAD));
    expect(texts(".search-place > .search-where").slice(0, 4)).toEqual([
      "notes.md · done · 10 places on 4 pages",
      "plan.md › One message that is right both ways · done · 2 places",
      "What the task is · in progress",
      "Which way to sync › 2. What was asked · 26 places on 25 pages",
    ]);
    expect(texts(".search-line")[0]).toBe("Reload button, not a file watch");
    expect(texts(".search-line mark").slice(0, 2)).toEqual(["Reload button", "Reload button"]);
  });

  it("says a page's title once where the words stand right under it", () => {
    const { hit } = lineIn(5, "a.md", "reload", "The plan");
    const file = { ...hit.file, says: "The plan" };
    const { texts } = open(
      answerOf([foundTask(5, "A task", "text", { hit: { ...hit, file }, places: 1 })]),
    );
    expect(texts(".search-where")).toEqual(["The plan · done"]);
  });

  it("leads from the name to the task or the file, and from the line to the file", () => {
    const { element } = open(answerOf(RELOAD));
    const to = (selector: string) =>
      [...element.querySelectorAll(selector)].map((e) => e.getAttribute("href"));
    expect(to(".task-row-title").slice(1, 4)).toEqual([
      "/tasks/LK-119",
      "/tasks/LK-120",
      "/notebook/projects/larkspur/research/sync.html",
    ]);
    expect(to(".search-place").slice(1, 4)).toEqual([
      "/notebook/projects/larkspur/tasks/LK-119/plan.md",
      "/tasks/LK-120",
      "/notebook/projects/larkspur/research/sync.html",
    ]);
  });

  it("names each result's project where all are searched, and an old version as one", () => {
    const { hit } = lineIn(5, "a.md", "reload");
    const old = foundTask(5, "A", "text", {
      hit: { ...hit, file: { ...hit.file, kept: true } },
      project: null,
    });
    const { texts } = open(answerOf([old]), { sought: { find: "reload" } });
    expect(texts(".search-where")).toEqual(["a.md · No project · done · an old version"]);
  });

  it("says how many there are, and leads to those of the other projects", async () => {
    const elsewhere = [
      { project: "quince", count: 1_200 },
      { project: null, count: 1 },
    ];
    const { said, onSeek } = open(answerOf(RELOAD, { elsewhere }));
    expect(said()).toEqual([
      "5 tasks and folders have them in the text. 1,201 more in other projects",
    ]);
    await press("1,201 more in other projects");
    expect(onSeek).toHaveBeenCalledWith({ isEverywhere: true });
    const size: Sought = { find: "size" };
    expect(saidIn(sizes(1), size)).toEqual(["1 task or folder has it in the text."]);
    const names = [namedTask(1, "A size")];
    expect(saidIn(answerOf([], { names }), size)).toEqual(["1 name."]);
    expect(saidIn({ ...sizes(1), names, nameCount: 1 }, size)).toEqual([
      "1 name, and 1 task or folder whose text has it.",
    ]);
  });

  it("says that nothing was found, and where it looked", () => {
    const none = answerOf([]);
    expect(saidIn(none, { find: " a b ", project: "larkspur" })).toEqual([
      "Nothing has “a b”, in larkspur or any other project.",
    ]);
    expect(saidIn(none, { find: "a", project: null })).toEqual([
      "Nothing has “a”, in a project or outside one.",
    ]);
    expect(saidIn(none, { find: "a" })).toEqual(["Nothing in any project has “a”."]);
    const other = answerOf([], { elsewhere: [{ project: "larkspur", count: 2 }] });
    expect(saidIn(other, { find: "a", project: null })).toEqual([
      "Nothing outside a project has “a”. 2 in other projects",
    ]);
  });

  it("says that nothing was found only of what was listed, where that isn't all", () => {
    const some = { more: true };
    const inAll = { find: "mermiad" };
    const leftOut = "The notebook is too large to list whole, so some files were left out.";
    const none = "Nothing was found for “mermiad” in what was listed.";
    expect(saidIn(answerOf([], some), { ...inAll, project: "larkspur" })).toEqual([none, leftOut]);
    expect(saidIn(answerOf([], some), inAll)).toEqual([none, leftOut]);
    expect(saidIn(answerOf([], { ...some, names: [...MERMAID] }), inAll)[0]).toContain(
      `${none} These names are like it.`,
    );
  });

  it("speaks of tasks where they alone are searched, and of those left out by their state", async () => {
    const tasks: Sought = { find: "a", project: "larkspur", of: "tasks" };
    expect(open(sizes(1_200), { sought: tasks }).said()).toEqual([
      "1,200 tasks have it in the text.",
    ]);
    expect(open(sizes(1), { sought: tasks }).said()).toEqual(["1 task has it in the text."]);
    const picky: Sought = { ...tasks, state: "done", since: "2026-12-26" };
    const { said, onSeek } = open(answerOf([]), { sought: picky, wider: 12 });
    expect(said()).toEqual([
      "No task in that state from that time has “a”, in larkspur or any other project. 12 of any state and time",
    ]);
    await press("12 of any state and time");
    expect(onSeek).toHaveBeenCalledWith({ isOfAny: true });
  });

  it("never says that nothing was found by a search that ran out of time", async () => {
    const again = vi.fn<() => void>();
    const { said } = open(answerOf([], { outOfTime: true, more: true, leftOut: 37_706 }), {
      again,
    });
    expect(said()).toEqual([
      "The search ran out of time before it found anything.",
      "It stopped after 3 seconds, with 37,706 files not looked in. Search again to get further",
    ]);
    await press("Search again to get further");
    expect(again).toHaveBeenCalledOnce();
    expect(open(answerOf(RELOAD, { outOfTime: true })).said()).toEqual([
      "5 tasks and folders have them in the text so far.",
      "It stopped after 3 seconds, before it knew every file. Search again to get further",
    ]);
  });

  it("says what it couldn't look in", () => {
    const { said } = open(answerOf(RELOAD, { leftOut: 1, more: true }));
    expect(said().slice(1)).toEqual([
      "1 file couldn't be looked in: too large, or Bazhen isn't allowed to read it.",
      "The notebook is too large to list whole, so some files were left out.",
    ]);
  });

  it("shows some of what has one word fewer, and leads to all of it", async () => {
    const fewer = [
      { word: "wiindow", sought: { find: "size" }, found: sizes(6) },
      { word: "size", sought: { find: "wiindow", project: "larkspur" }, found: sizes(1) },
    ];
    const { texts, onSeek } = open(answerOf([]), { fewer });
    expect(texts(".list-section-head")).toEqual(["Without “wiindow”6", "Without “size”1"]);
    expect(texts(".task-row-title").length).toBe(6);
    const names = [...MAILBOX];
    const found = { ...sizes(6), names, nameCount: 5 };
    const named = open(answerOf([]), {
      fewer: [{ word: "x", sought: { find: "mailbox" }, found }],
    });
    expect(named.texts(".task-row-title")).toEqual(names.map(({ name }) => name));
    expect(button("All 11 for “mailbox”")).toBeDefined();
    await press("All 6 for “size”");
    expect(onSeek).toHaveBeenCalledWith({ find: "size", isEverywhere: true });
  });

  it("reads more of the text where there is more", async () => {
    const readMore = vi.fn<() => void>();
    open(answerOf(RELOAD.slice(0, 3), { next: "n" }), { readMore });
    await press("Show more");
    expect(readMore).toHaveBeenCalledOnce();
    act(() => roots.pop()?.unmount());
    open(answerOf(RELOAD.slice(0, 3), { next: "n" }));
    expect(isOff("Show more")).toBe(true);
    act(() => roots.pop()?.unmount());
    open(answerOf(RELOAD), { readMore });
    expect(button("Show more")).toBeUndefined();
  });

  it("says that a search failed over what was found before, and tries again", async () => {
    const again = vi.fn<() => void>();
    const { texts } = open(answerOf(RELOAD), { failure: "no answer", again });
    expect(texts(".error-state-message")).toEqual(["Couldn't search: no answer"]);
    expect(texts(".task-row-title").length).toBe(5);
    await press("Retry");
    expect(again).toHaveBeenCalledOnce();
    const first = open(answerOf([]), { held: null, failure: "no answer" });
    expect(first.texts(".error-state-message")).toEqual(["Couldn't search: no answer"]);
  });
});
