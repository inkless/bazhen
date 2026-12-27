// @vitest-environment happy-dom
import { act, createElement } from "react";
import { type Root, createRoot } from "react-dom/client";
import { afterEach, describe, expect, it, vi } from "vitest";
import { NOW } from "../../subjects/notebook.fixture.ts";
import { answerOf, foundTask, lineIn, RELOAD } from "../../subjects/search.fixture.ts";
import type { Fewer, Search, Searching, SearchPart, Sought } from "../../subjects/search.ts";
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
  unfolded?: readonly SearchPart[];
};

const IN_LARKSPUR: Sought = { find: "reload button", project: "larkspur" };

function open(
  found: Search,
  { sought = IN_LARKSPUR, fewer, wider, unfolded = [], ...searching }: Given = {},
) {
  const onSeek = vi.fn<SearchResultsProps["onSeek"]>();
  const element = document.createElement("div");
  document.body.append(element);
  const root = createRoot(element);
  roots.push(root);
  const drawn: Searching = {
    held: { sought, found, at: NOW, turn: 0, unfolded, isReadOn: false },
    isSearching: false,
    failure: null,
    again: vi.fn<() => void>(),
    readMore: undefined,
    unfold: vi.fn<Searching["unfold"]>(),
    ...searching,
  };
  act(() =>
    root.render(
      createElement(SearchResults, {
        searching: drawn,
        fewer: fewer ?? null,
        wider: wider ?? null,
        now: NOW,
        onSeek,
      }),
    ),
  );
  const texts = (selector: string) =>
    [...element.querySelectorAll(selector)].map((e) => e.textContent);
  return { element, texts, onSeek, said: () => texts(".search-results > p:not([aria-live])") };
}

const sizes = (count: number) =>
  answerOf(Array.from({ length: count }, (_, n) => foundTask(n + 1, "A size", "name")));

describe("SearchResults", () => {
  it("puts each result under the place its words were found, the best first", async () => {
    const unfold = vi.fn<Searching["unfold"]>();
    const { element, texts } = open(answerOf(RELOAD), { unfold });
    // A browser takes each word there as an id.
    const labels = [...element.querySelectorAll("section")]
      .flatMap((section) => String(section.getAttribute("aria-labelledby")).split(" "))
      .map((id) => document.getElementById(id));
    expect(labels.map((label) => label?.textContent)).toEqual(texts("h2"));
    expect(texts(".list-section-head")).toEqual([
      "In the name1",
      "In a heading1",
      "In the text3",
      "The words apart, on one page1",
      "Only in a file's name1",
    ]);
    expect(texts(".task-row-title")).toEqual([
      "The reload button stays",
      "One configuration",
      "A build mismatch says reload",
      "The brief says it",
      "research",
    ]);
    await press("Show 1 with the words in different places");
    await press("Show 1 found only by a file's name");
    expect(unfold.mock.calls.map(([part]) => part)).toEqual(["apart", "fileName"]);
    const all = open(answerOf(RELOAD), { unfolded: ["apart", "fileName"] });
    expect(all.texts(".task-row-title").slice(5)).toEqual(["The words apart", "A picture"]);
  });

  it("folds nothing that stands alone", () => {
    expect(open(answerOf(RELOAD.slice(6))).texts(".task-row-title")).toEqual(["A picture"]);
  });

  it("folds only files' names under words apart, so that a row always shows", () => {
    const { texts } = open(answerOf(RELOAD.slice(5)));
    expect(texts(".task-row-title")).toEqual(["The words apart"]);
    expect(button("Show 1 found only by a file's name")).toBeDefined();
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
      "6 results, the best first. 1 more in other projects",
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
    expect(texts(".search-place > .search-where").slice(1)).toEqual([
      "notes.md · done · 10 places on 4 pages",
      "plan.md › One message that is right both ways · done · 2 places",
      "What the task is · in progress",
      "Which way to sync › 2. What was asked · 26 places on 25 pages",
    ]);
    expect(texts(".search-line")[1]).toBe("Reload button, not a file watch");
    expect(texts(".search-line mark").slice(1, 3)).toEqual(["Reload", "button"]);
  });

  it("says a page's title once where the words stand right under it", () => {
    const { hit } = lineIn(5, "a.md", "reload", "The plan");
    const file = { ...hit.file, says: "The plan" };
    const { texts } = open(
      answerOf([foundTask(5, "A task", "text", { hit: { ...hit, file }, places: 1 })]),
    );
    expect(texts(".search-where")).toEqual(["The plan · done"]);
  });

  it("names a file found by its name or its place by its path, and says how many more fit", () => {
    const { hit } = lineIn(5, "pictures/index.html", null);
    const said = { ...hit, file: { ...hit.file, says: "The new rows" } };
    const all = [
      foundTask(5, "A task", "number", { hit, named: 1 }),
      foundTask(6, "A task", "number", { hit: said, named: 2 }),
      foundTask(7, "A task", "number", { hit, named: 4 }),
    ];
    const { texts } = open(answerOf(all));
    expect(texts(".search-where")).toEqual([
      "pictures/index.html · done",
      "pictures/index.html · The new rows · done · 1 more file fits",
      "pictures/index.html · done · 3 more files fit",
    ]);
  });

  it("leads from the name to the task or the file, and from the line to the file", () => {
    const { element } = open(answerOf(RELOAD));
    const to = (selector: string) =>
      [...element.querySelectorAll(selector)].map((e) => e.getAttribute("href"));
    expect(to(".task-row-title").slice(2)).toEqual([
      "/tasks/LK-119",
      "/tasks/LK-120",
      "/notebook/projects/larkspur/research/sync.html",
    ]);
    expect(to(".search-place").slice(2)).toEqual([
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
    expect(said()).toEqual(["6 results, the best first. 1,201 more in other projects"]);
    await press("1,201 more in other projects");
    expect(onSeek).toHaveBeenCalledWith({ isEverywhere: true });
    expect(open(sizes(1)).said()).toEqual(["1 result."]);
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

  it("speaks of tasks where they alone are searched, and of those left out by their state", async () => {
    const tasks: Sought = { find: "a", project: "larkspur", of: "tasks" };
    expect(open(sizes(1_200), { sought: tasks }).said()).toEqual(["1,200 tasks, the best first."]);
    expect(open(sizes(1), { sought: tasks }).said()).toEqual(["1 task."]);
    const picky: Sought = { ...tasks, state: "done", since: "2026-12-26" };
    const { said, onSeek } = open(answerOf([]), { sought: picky, wider: 12 });
    expect(said()).toEqual([
      "No task in that state from that time has “a”, in larkspur or any other project. 12 of any state and time",
    ]);
    await press("12 of any state and time");
    expect(onSeek).toHaveBeenCalledWith({ isOfAny: true });
  });

  it("says that only files' names have it, over those files", () => {
    const named = RELOAD.slice(6);
    expect(saidIn(answerOf(named), { find: "reload" })).toEqual([
      "Only files' names have “reload”, and nothing that is written.",
    ]);
    expect(saidIn(answerOf(named, { outOfTime: true, leftOut: 2 }), { find: "reload" })[0]).toBe(
      "Only files' names have “reload” so far.",
    );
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
      "6 results so far, the best first.",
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
    await press("All 6 for “size”");
    expect(onSeek).toHaveBeenCalledWith({ find: "size", isEverywhere: true });
  });

  it("reads more where there is more, but not under a part that is folded", async () => {
    const readMore = vi.fn<() => void>();
    open(answerOf(RELOAD.slice(0, 3), { next: "n" }), { readMore });
    await press("Show more");
    expect(readMore).toHaveBeenCalledOnce();
    act(() => roots.pop()?.unmount());
    open(answerOf(RELOAD.slice(0, 3), { next: "n" }));
    expect(isOff("Show more")).toBe(true);
    act(() => roots.pop()?.unmount());
    open(answerOf(RELOAD, { next: "n" }), { readMore });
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
