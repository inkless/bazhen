import { before } from "./notebook.fixture.ts";
import type { Search, SearchFile, SearchPart, SearchResult } from "./search.ts";

const NONE = { number: 0, name: 0, heading: 0, text: 0, apart: 0, fileName: 0 };

/** The file at `path` of the folder at `folder`, calling itself `says` where that is more than its name. */
export const foundFile = (
  folder: string,
  path: string,
  says: string | null = null,
): SearchFile => ({
  path,
  address: `${folder}/${path}`,
  modifiedAt: before(90),
  kept: false,
  says,
});

/** The task LK-`n` called `title`, found in `part`, or what `over` makes of it. */
export function foundTask(
  n: number,
  title: string,
  part: SearchPart,
  over: Partial<SearchResult> = {},
): SearchResult {
  const task = {
    id: `task_${"0".repeat(12)}70008${String(n).padStart(15, "0")}`,
    shortId: `LK-${n}`,
    title,
    stands: "done",
  } as const;
  const below = `tasks/LK-${n}`;
  return {
    task,
    project: "larkspur",
    below,
    at: before(90),
    part,
    hit: null,
    places: 0,
    pages: 0,
    named: 0,
    files: [],
    fileCount: 1,
    ...over,
  };
}

/** The line `line` of the file at `path` of LK-`n`. */
export const lineIn = (
  n: number,
  path: string,
  line: string | null,
  under: string | null = null,
) => ({
  hit: { file: foundFile(`projects/larkspur/tasks/LK-${n}`, path), line, under },
  places: line === null ? 0 : 1,
  pages: line === null ? 0 : 1,
  named: line === null ? 1 : 0,
});

/** An answer with `results`, each part counting its own, or what `over` makes of it. */
export function answerOf(results: readonly SearchResult[], over: Partial<Search> = {}): Search {
  const counts = { ...NONE };
  for (const { part } of results) counts[part] += 1;
  return {
    results: [...results],
    counts,
    elsewhere: [],
    leftOut: 0,
    more: false,
    outOfTime: false,
    next: null,
    ...over,
  };
}

/** What "reload button" finds in every part of a small notebook. */
export const RELOAD: readonly SearchResult[] = [
  foundTask(214, "The reload button stays", "name", {
    ...lineIn(214, "plan.md", "The button moves over to the menus later.", "Context"),
    places: 1,
  }),
  foundTask(193, "One configuration", "heading", {
    ...lineIn(193, "notes.md", "Reload button, not a file watch"),
    places: 10,
    pages: 4,
  }),
  foundTask(119, "A build mismatch says reload", "text", {
    ...lineIn(
      119,
      "plan.md",
      "The Reload button stays, because a phone can't run the commands.",
      "One message that is right both ways",
    ),
    places: 2,
  }),
  foundTask(120, "The brief says it", "text", {
    hit: { file: null, line: "Add a reload button.", under: null },
    places: 1,
    task: { ...foundTask(120, "The brief says it", "text").task!, stands: "held" },
  }),
  {
    ...foundTask(1, "", "text"),
    task: null,
    below: "research",
    places: 26,
    pages: 25,
    hit: {
      file: foundFile("projects/larkspur/research", "sync.html", "Which way to sync"),
      line: "… I'd rather have a reload button, that button can move …",
      under: "2. What was asked",
    },
  },
  foundTask(77, "The words apart", "apart", lineIn(77, "log.md", "Reload it by hand.")),
  foundTask(78, "A picture", "fileName", lineIn(78, "reload/button.png", null)),
];
