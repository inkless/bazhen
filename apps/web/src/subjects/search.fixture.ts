import { before } from "./notebook.fixture.ts";
import type { Search, SearchFile, SearchName, SearchPart, SearchResult } from "./search.ts";

const NONE = { heading: 0, text: 0, apart: 0 };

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

const taskOf = (n: number, title: string) =>
  ({
    id: `task_${"0".repeat(12)}70008${String(n).padStart(15, "0")}`,
    shortId: `LK-${n}`,
    title,
    stands: "done",
  }) as const;

/** The task LK-`n` called `title`, found in `part`, or what `over` makes of it. */
export function foundTask(
  n: number,
  title: string,
  part: SearchPart = "text",
  over: Partial<SearchResult> = {},
): SearchResult {
  const task = taskOf(n, title);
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
    files: [],
    fileCount: 1,
    ...over,
  };
}

/** The line `line` of the file at `path` of LK-`n`. */
export const lineIn = (n: number, path: string, line: string, under: string | null = null) => ({
  hit: { file: foundFile(`projects/larkspur/tasks/LK-${n}`, path), line, under },
  places: 1,
  pages: 1,
});

const NAMED: Omit<SearchName, "of" | "name"> = {
  task: null,
  project: "larkspur",
  below: "",
  path: "",
  at: before(90),
  file: null,
  fileCount: 0,
  alike: 0,
  like: null,
};

/** The task LK-`n` called `name`, by its name, or what `over` makes of it. */
export const namedTask = (n: number, name: string, over: Partial<SearchName> = {}): SearchName => ({
  ...NAMED,
  of: "task",
  name,
  task: taskOf(n, name),
  ...over,
});

/** The folder called `name` in the one `below` larkspur's, by its name. */
export const namedFolder = (
  name: string,
  below: string,
  over: Partial<SearchName> = {},
): SearchName => ({
  ...NAMED,
  of: "folder",
  name,
  below,
  path: `projects/larkspur/${below}/${name}`,
  fileCount: 123,
  ...over,
});

/** The file called `name` in the folder of LK-`n`, a task called `title`, by its name. */
export const namedFile = (
  name: string,
  [n, title]: readonly [number, string],
  over: Partial<SearchName> = {},
): SearchName => ({
  ...NAMED,
  of: "file",
  name,
  task: taskOf(n, title),
  file: foundFile(`projects/larkspur/tasks/LK-${n}`, name),
  ...over,
});

/** An answer with `results`, each part counting its own, or what `over` makes of it. */
export function answerOf(results: readonly SearchResult[], over: Partial<Search> = {}): Search {
  const counts = { ...NONE };
  for (const { part } of results) counts[part] += 1;
  return {
    names: [],
    nameCount: over.names?.length ?? 0,
    namesNext: null,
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

/** What is called "mailbox" in a small notebook. */
export const MAILBOX: readonly SearchName[] = [
  namedFolder("old-mailbox", "leads/lark-lead"),
  namedTask(228, "The fold test sees an extra mailbox"),
  namedTask(163, "Mailbox keeps a closed agent's timers"),
  namedFile("mailbox.html", [149, "How a message goes"], { below: "pages" }),
  namedFile("mailbox.png", [149, "How a message goes"], { below: "pictures" }),
];

/** Names of a common word, the first of which stands for many others. */
export const PLANS: readonly SearchName[] = [
  namedFile("plan.md", [256, "Mermaid charts in Notebook pages"], { alike: 1_160 }),
  namedFile("plan-polish.md", [201, "Comments on a page an agent made"]),
  namedTask(181, "One switch for each project's plans"),
  namedTask(171, "Plan for the move, with a way back"),
  namedTask(170, "Plan the way back"),
];

/** What is called like "mermiad", which nothing has. */
export const MERMAID: readonly SearchName[] = [
  namedFile("mermaid.html", [242, "Charts, drawn by Bazhen"], { like: "mermaid" }),
  namedTask(256, "Mermaid charts in Notebook pages", { like: "mermaid" }),
  namedTask(242, "Design: mermaid charts in pages", { like: "mermaid" }),
];

/** What "reload button" finds in every part of a small notebook. */
export const RELOAD: readonly SearchResult[] = [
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
];
