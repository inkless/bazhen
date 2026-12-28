import type { PageTreeRow } from "@bazhen/web-ui/PageTree.tsx";
import { pathOf } from "../../shell/routes.ts";
import type { Levels, NotebookRow } from "../../subjects/notebook-level.ts";
import { placeOf } from "../../subjects/task-files.ts";
import { fileRoute } from "../task-files/folder.ts";

/**
 * What a tree is of: the folder at `at`, a path in the notebook. Of the notebook itself, every
 * project stands where their folder would, before the rest, or that is left out.
 */
export interface Top {
  readonly at: string;
  readonly without?: "projects";
}

/** The folder of every project's. */
const PROJECTS = "projects";

/** The most rows a level has more at once, as the daemon answers them. */
const PART = 200;

const hasProjects = ({ at, without }: Top) => at === "" && without === undefined;

/** The folders a tree's own rows are read from. */
const topsOf = (top: Top) => (hasProjects(top) ? [top.at, PROJECTS] : [top.at]);

/** A folder's id in a tree, by its path. */
export const folderId = (path: string) => `${path}/`;

/** The path of the folder that a row to do something about has the `id` of. */
export const folderOfAction = (id: string) => id.slice(0, id.lastIndexOf("//"));

/** The folders whose rows a tree shows while those of the ids `open` are. */
export function foldersRead(top: Top, open: ReadonlySet<string>): readonly string[] {
  const tops = topsOf(top);
  const start = top.at === "" ? "" : folderId(top.at);
  const isShown = (path: string): boolean => {
    if (!path.startsWith(start) || (top.without !== undefined && path.startsWith(`${PROJECTS}/`))) {
      return false;
    }
    const above = path.slice(0, Math.max(0, path.lastIndexOf("/")));
    return tops.includes(above) || (open.has(folderId(above)) && isShown(above));
  };
  const paths = [...open].map((id) => id.slice(0, -1));
  return [...tops, ...paths.filter((path) => !tops.includes(path) && isShown(path))];
}

type ReadLevel = Levels["levels"] extends ReadonlyMap<string, infer One> ? One : never;

const READING = { status: "reading" } as const;

/** Whether the folder is known to hold nothing, or not to be there. */
const hasNoRows = (read: ReadLevel | undefined) =>
  read?.status === "ready"
    ? read.data.rows.length === 0
    : read?.status === "failed" && read.code === "not_found";

/**
 * Whether there is anything at a tree's top, or why that isn't known. It is being read until every
 * folder that stands there is: one that came later would push the others down, under a pointer.
 */
export function standingOf(
  top: Top,
  levels: Levels["levels"],
): "reading" | "nothing" | "something" | { readonly why: string } {
  const isProjects = (row: NotebookRow) => top.at === "" && row.address === PROJECTS;
  const reads = topsOf(top).map((path) => levels.get(path) ?? READING);
  if (reads.some(({ status }) => status === "reading")) return "reading";
  for (const read of reads) {
    if ("data" in read && read.data?.rows.some((row) => !isProjects(row))) return "something";
    if (read.status === "failed" && read.code !== "not_found") return { why: read.message };
  }
  return "nothing";
}

export type TreeOf = {
  top: Top;
  levels: Levels["levels"];
  open: ReadonlySet<string>;
  /** The page that is open, by its path in the notebook. */
  place?: string | undefined;
  /** What is said of a file at its row's end. */
  say?: (file: NonNullable<NotebookRow["file"]>) => string;
};

export const note = (path: string, label: string): PageTreeRow => ({
  is: "note",
  id: `${path}//note`,
  label,
});

/** The rows of a tree, each open folder with its own. */
export function treeRows({ top, levels, open, place, say }: TreeOf): readonly PageTreeRow[] {
  const rowOf = (row: NotebookRow): PageTreeRow => {
    const path = placeOf(row);
    const { name, kind, file, task, project } = row;
    if (kind === "leftOut") {
      return { is: "off", id: folderId(path), label: name, aside: "not shown" };
    }
    if (kind === "file") {
      const aside = file === null ? undefined : say?.(file);
      const href = pathOf(fileRoute(row));
      return { is: "page", id: path, label: name, href, ...(aside && { aside }) };
    }
    const id = folderId(path);
    // One that is closed has no rows to see: a note says that it can be opened.
    const rows = open.has(id) ? rowsIn(path) : [note(path, "Loading")];
    const label = task?.title ?? project ?? name;
    return {
      is: "folder",
      id,
      label,
      rows,
      ...(task?.shortId && { lead: task.shortId }),
      ...(!open.has(id) && place?.startsWith(id) && { holdsCurrent: true }),
    };
  };
  const rowsIn = (path: string): readonly PageTreeRow[] => {
    const read = levels.get(path);
    const level = read !== undefined && "data" in read ? read.data : undefined;
    if (read === undefined || level === undefined) {
      const why = read?.status === "failed" ? `Couldn't read it: ${read.message}` : "Loading";
      return [note(path, why)];
    }
    const { rows, rest, cut, hidden } = level;
    if (rows.length === 0) return [note(path, hidden ? "Only hidden files" : "Empty")];
    const more: PageTreeRow = {
      is: "action",
      id: `${path}//more`,
      label: `Show ${Math.min(PART, rest)} ${rows.at(-1)?.task ? "older" : "more"}`,
      aside: `of ${rest.toLocaleString("en")}`,
    };
    return [
      ...rows.map(rowOf),
      ...(rest > 0 ? [more] : []),
      ...(rest === 0 && cut ? [note(path, "There may be more than these.")] : []),
      ...(read.status === "failed"
        ? [note(`${path}//again`, `Couldn't read it again: ${read.message}`)]
        : []),
    ];
  };
  const own = rowsIn(top.at);
  if (top.at !== "") return own;
  const rest = own.filter(({ id }) => id !== folderId(PROJECTS));
  return hasNoRows(levels.get(PROJECTS)) || !hasProjects(top)
    ? rest
    : [...rowsIn(PROJECTS), ...rest];
}
