// @vitest-environment happy-dom
import { act, createElement } from "react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { ProjectsProvider } from "../../shell/project.tsx";
import { type Groups, type Listed, projectsBody, rowsBody } from "../../shell/projects.fixture.ts";
import { NOW } from "../../subjects/notebook.fixture.ts";
import { answerOf, foundFile, foundTask, lineIn } from "../../subjects/search.fixture.ts";
import type { Search } from "../../subjects/search.ts";
import { listing, on, type WrittenAt } from "../../subjects/written.fixture.ts";
import { fakeSight } from "../list/list-end.fixture.ts";
import { mounted } from "../needs-you/needs.fixture.ts";
import { pressKey, searching, typedNow, typeIn } from "../search/search-box.fixture.ts";
import { press, settle } from "../tasks/forms.fixture.ts";
import { NotebookChoicesProvider } from "./choices.tsx";
import { switchTo, switchedTo } from "../list/project-switch.fixture.ts";
import { NotebookScreen } from "./NotebookScreen.tsx";

const { mount, unmount } = mounted();
let sight: ReturnType<typeof fakeSight>;
beforeEach(() => {
  sight = fakeSight();
});
afterEach(() => {
  unmount();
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
};

/** The page over what is `written`, with the person in the first project that has an agent. */
async function open({
  written = WRITTEN,
  answer = (_query, path) => listing(written)(path),
  searched = () => answerOf([]),
  fleet = FLEET,
  projects = PROJECTS,
}: Given = {}) {
  const page = mount((path) => {
    const { pathname, searchParams } = new URL(path, "http://a");
    if (pathname !== "/v1/search") return undefined;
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
          isShown ? createElement(NotebookScreen, { now: NOW }) : null,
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
  return { texts, show, names: () => texts("h2"), numbers: () => texts(".task-row-id") };
}

/** Picks `to` in the switch of projects, which is at `from` now. */
async function pick(from: string, to: string) {
  expect(switchedTo()).toBe(from);
  const offered = switchTo(to);
  await settle();
  return offered;
}

/** Picks `to` in the menu whose button says `from`. */
async function choose(from: string, to: string) {
  await press(from);
  const items = [...document.querySelectorAll<HTMLElement>("[role=menuitemradio]")];
  act(() => items.find((item) => item.textContent === to)?.click());
  await settle();
}

const SIX = [1, 2, 3, 4, 5, 6].map((n) => foundTask(n, "A size", "name"));

/** What "wiindow size" finds in larkspur and in every project, and what has one word fewer. */
const SIZES: Readonly<Record<string, Search>> = {
  "size in larkspur": answerOf(SIX),
  "wiindow size in larkspur": answerOf([], { elsewhere: [{ project: "quince", count: 1 }] }),
  "wiindow size in undefined": answerOf([foundTask(9, "Elsewhere", "name")]),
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
      searched: ({ kind }) =>
        answerOf([foundTask(1, "Found", "name")].filter(() => kind === undefined)),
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
      searched: ({ find }) => answerOf([foundTask(1, String(find), "name")]),
    });
    await typeIn(
      `${window.location.origin}/notebook/projects/larkspur/tasks/LK-1/the%20plan.md#end`,
    );
    expect(texts(".task-row-title")).toEqual(["projects/larkspur/tasks/LK-1/the plan.md"]);
  });

  it("searches though the notebook can't be listed", async () => {
    const { texts } = await open({
      answer: () => Promise.reject(new Error("the daemon doesn't answer")),
      searched: () => answerOf([foundTask(1, "Found", "name")]),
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
      searched: ({ project }) => answerOf([foundTask(1, `${project} ${(asked += 1)}`, "name")]),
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
      searched: () => answerOf([foundTask(1, "One", "name"), foundTask(2, "Two", "name")]),
    });
    await typeIn("map");
    expect([pressKey("ArrowDown", true), pressKey("ArrowDown"), pressKey("ArrowUp")]).toEqual([
      "One",
      "Two",
      "One",
    ]);
    expect(pressKey("ArrowUp")).toBe("the box");
  });
});
