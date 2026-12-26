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
