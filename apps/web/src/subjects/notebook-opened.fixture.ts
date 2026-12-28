import { before } from "./notebook.fixture.ts";
import type { OpenedFile } from "./notebook-opened.ts";
import { wireId } from "./subjects.fixture.ts";

/** The task of short id LK-`n`. */
const task = (n: number, title: string) => ({
  id: wireId("task", n),
  shortId: `LK-${n}`,
  title,
});

/** The file at `path` of `folder`, opened so many `minutes` before the made-up notebook's clock. */
export const openedFile = (
  folder: string,
  path: string,
  minutes: number,
  of: Partial<OpenedFile> = {},
): OpenedFile => ({
  address: `${folder}/${path}`,
  path,
  says: null,
  project: "larkspur",
  task: null,
  openedAt: before(minutes),
  ...of,
});

const SYNC = task(1038, "Say what the sync is waiting for");

/** Five pages opened last: of a task, of a project itself, and one that says what it is. */
export const OPENED: readonly OpenedFile[] = [
  openedFile("projects/larkspur/tasks/LK-1038", "plan.md", 4, { task: SYNC }),
  openedFile("projects/larkspur", "playbook.md", 52, { says: "How work is done on Larkspur" }),
  openedFile("projects/larkspur/tasks/LK-1038", "pages/waiting/index.html", 65, {
    says: "Four ways to say it waits",
    task: SYNC,
  }),
  openedFile("projects/larkspur/tasks/LK-987", "timings.md", 19 * 60, {
    says: "How long a sync takes on a slow network",
    task: task(987, "Measure the sync"),
  }),
  openedFile("tasks/LK-412", "notes.md", 2 * 24 * 60, {
    says: "What people call their devices",
    project: null,
    task: task(412, "Name the devices"),
  }),
];

/** Answers what is asked of the pages opened last: those of `files` in the project asked for, until they are cleared, which fails where `whyKept` says so. */
export function openedLast(files: readonly OpenedFile[], whyKept?: string) {
  let kept = files;
  return (path: string): unknown => {
    const { pathname, searchParams } = new URL(path, "http://a");
    const isClear = pathname === "/v1/notebook-opened/clear";
    if (isClear && whyKept !== undefined) return Promise.reject(new Error(whyKept));
    if (isClear) kept = [];
    else if (pathname !== "/v1/notebook-opened") return undefined;
    const project = searchParams.get("project");
    return {
      files: kept.filter((file) => project === null || (file.project ?? "") === project),
    };
  };
}
