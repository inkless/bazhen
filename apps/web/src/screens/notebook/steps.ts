import type { NotebookFolder } from "../../subjects/task-files.ts";
import { folderId } from "./tree.ts";

/** One of the folders above a page, by its path in the notebook. */
export interface Step {
  readonly name: string;
  readonly path: string;
}

/**
 * The folders above a page in `folder`, from the notebook down to what the page belongs to: its task,
 * else its project, else the folder it is in at the top.
 */
export function stepsTo({
  path,
  below,
  project,
  task,
}: NotebookFolder): readonly [Step, ...Step[]] {
  const whole: Step = { name: "Notebook", path: "" };
  const own: Step = { name: task?.shortId ?? task?.title ?? "", path };
  if (project === null) {
    const [top = ""] = path.split("/");
    if (task !== null) return [whole, own];
    return top === "" ? [whole] : [whole, { name: top, path: top }];
  }
  const at = below === "" ? path : path.slice(0, -(below.length + 1));
  const its: Step = { name: project, path: at };
  return task === null ? [whole, its] : [whole, its, own];
}

/** The path of the folder that what is at `path` is in. */
export const folderOf = (path: string) => path.slice(0, Math.max(0, path.lastIndexOf("/")));

/**
 * The folder that a list of the one at `path` leads up to, a folder at a time: every project stands in
 * the notebook's own, so the folder they are in is passed over.
 */
export function above(path: string): string {
  const up = folderOf(path);
  return up === "projects" ? "" : up;
}

/** Whether `path` is in the folder at `top`, however deep. */
export const isIn = (path: string, top: string) => top === "" || path.startsWith(folderId(top));

/** The ids of the folders between the one at `top` and what is at `place`. */
export function foldersTo(top: string, place: string): readonly string[] {
  const ids: string[] = [];
  for (let at = folderOf(place); at !== top && isIn(at, top) && at !== ""; at = folderOf(at)) {
    ids.unshift(folderId(at));
  }
  return ids;
}
