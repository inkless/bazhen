import type { FolderFile, NotebookFolder } from "./task-files.ts";

/** The clock the made-up notebook's ages are counted to. */
export const NOW = Date.parse("2026-12-26T12:00:00.000Z");

const MINUTE = 60_000;

/** The time `minutes` before `NOW`, or after it for fewer than none. */
export const before = (minutes: number): string => new Date(NOW - minutes * MINUTE).toISOString();

/** Files written so many minutes before `NOW`, by their paths in the folder at `path`. */
export const filesIn = (path: string, written: Readonly<Record<string, number>>): FolderFile[] =>
  Object.entries(written).map(([name, minutes]) => ({
    path: name,
    address: path === "" ? name : `${path}/${name}`,
    bytes: 2048,
    modifiedAt: before(minutes),
    kept: false,
  }));

/** The folder at `below` in `project`, or among the tasks in none, with `written` in it. */
export function folderOf(
  project: string | null,
  below: string,
  written: Readonly<Record<string, number>>,
  of: Partial<NotebookFolder> = {},
): NotebookFolder {
  const top = project === null ? "tasks" : `projects/${project}`;
  const path = below === "" ? top : `${top}/${below}`;
  return { path, project, below, task: null, files: filesIn(path, written), more: false, ...of };
}

const HOUR = 60;
const DAY = 24 * HOUR;

/** The folder of the task of short id `shortId`, called `title`, in `project` or in none. */
export function taskFolder(
  project: string | null,
  shortId: string,
  title: string,
  written: Readonly<Record<string, number>>,
): NotebookFolder {
  const task = {
    id: `task_${"0".repeat(12)}70008${shortId.replace(/\D/g, "").padStart(15, "0")}`,
    shortId,
    title,
  };
  return folderOf(project, project === null ? shortId : `tasks/${shortId}`, written, { task });
}

/** `count` files, each written an hour before the last and the first at `from` minutes. */
const older = (count: number, from: number) =>
  Object.fromEntries(
    Array.from({ length: count }, (_, n) => [`notes/part-${n + 1}.md`, from + n * HOUR]),
  );

/** A notebook of three projects and some tasks in none, as a person has after a few weeks. */
export const FOLDERS: readonly NotebookFolder[] = [
  folderOf("larkspur", "", { "standing-decisions.md": DAY, "playbook.md": 6 * DAY }),
  folderOf("larkspur", "releases/notes-0-9", { "what-changed.html": 4, "merged-since-0-8.md": 26 }),
  taskFolder("larkspur", "LK-214", "Keep both when the same paragraph changed on two devices", {
    "handoff.md": 12,
    "timings.html": 20,
    "merge-rules.md": HOUR,
    ...older(17, 2 * HOUR),
  }),
  folderOf("larkspur", "research", { "sync-options.html": 2 * HOUR }),
  taskFolder("larkspur", "LK-207", "Say which device a kept paragraph came from", {
    "plan.md": 3 * HOUR,
    "two-devices.png": 3 * HOUR,
    "notes.md": 5 * HOUR,
    ...older(11, 6 * HOUR),
  }),
  taskFolder("larkspur", "LK-198", "Move old notes to the new table", { "plan.md": DAY }),
  taskFolder("field-notes", "FN-31", "Draw the map without the network", {
    "handoff.md": 35,
    "map-offline.png": 40,
    "plan.md": 4 * HOUR,
    ...older(8, 5 * HOUR),
  }),
  folderOf("quince", "", { "playbook.md": 9 * DAY }),
  taskFolder(null, "T-3", "Try the new model", { "notes.md": 50 }),
  taskFolder(null, "T-2", "Compare two laptops", { "laptops.html": 3 * DAY, "plan.md": 3 * DAY }),
];

/** Thirty tasks of twenty files each, in one project. */
export const THIRTY: readonly NotebookFolder[] = Array.from({ length: 30 }, (_, n) =>
  taskFolder("larkspur", `LK-${300 + n}`, `Piece of work ${n + 1}`, older(20, n * HOUR)),
);

/** Ten projects to pick from. */
export const TEN = [
  "larkspur",
  "field-notes",
  "quince",
  "harbour",
  "almanac",
  "teasel",
  "northwind",
  "copperleaf",
  "saltmarsh",
  "juniper",
];
