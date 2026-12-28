import type { NotebookLevel, NotebookRow } from "@bazhen/protocol/web";

const nameOf = (path: string) => path.slice(path.lastIndexOf("/") + 1);

const addressOf = (path: string) => path.split("/").map(encodeURIComponent).join("/");

/** The folder at `path` of the notebook, or what `over` makes of it. */
export const folderRow = (path: string, over: Partial<NotebookRow> = {}): NotebookRow => ({
  name: nameOf(path),
  address: addressOf(path),
  kind: "folder",
  file: null,
  project: null,
  task: null,
  ...over,
});

/** The file at `path` of the notebook, of 2 KB, last written at `modifiedAt`. */
export const fileRow = (path: string, modifiedAt = "2026-12-26T09:00:00.000Z"): NotebookRow => ({
  ...folderRow(path),
  kind: "file",
  file: { bytes: 2_150, modifiedAt },
});

type Rows = readonly NotebookRow[];
/** What a folder holds, or that and what else its level says. */
export type Held = Rows | { readonly rows: Rows; readonly hidden?: boolean; readonly of?: object };

const isRows = (held: Held): held is Rows => Array.isArray(held);

/** The level of the folder at `path` of those `held`, at most `most` rows after the one called `after`. */
export function levelAt(
  held: Readonly<Record<string, Held>>,
  path: string,
  after: string | null = null,
  most = 200,
): NotebookLevel {
  const found = held[path] ?? [];
  const { rows: all, hidden = false, of } = isRows(found) ? { rows: found } : found;
  const from = after === null ? 0 : all.findIndex(({ name }) => name === after) + 1;
  const rows = all.slice(from, from + most);
  const rest = all.length - from - rows.length;
  const next = rest === 0 ? null : (rows.at(-1)?.name ?? null);
  return { project: null, task: null, rows, rest, next, cut: false, hidden, ...of };
}

const PATH = "/v1/notebook-level";

/** Whether `path` asks for a level. */
export const asksLevel = (path: string) => path.startsWith(`${PATH}?`);

/**
 * Answers for the levels of the folders `held` by their paths, at most `most` rows a time, and for
 * any other folder as the daemon does.
 */
export const levelsOf = (held: Readonly<Record<string, Held>>, most?: number) => (path: string) => {
  const { searchParams } = new URL(path, "http://a");
  const at = searchParams.get("at") ?? "";
  if (Object.hasOwn(held, at)) return levelAt(held, at, searchParams.get("after"), most);
  const problem = { code: "not_found", message: "no such folder" };
  return Promise.reject(Object.assign(new Error(problem.message), { problem }));
};

const isFile = (row: NotebookRow) => Number(row.kind === "file");

/** What is said of a folder by its path: its row's own, and whose it is. */
export type Owned = Readonly<
  Record<string, Partial<Pick<NotebookRow, "project" | "task" | "kind">>>
>;

/**
 * Every folder that `files` are in, the notebook's own too, each with its folders before its files,
 * and what is said of one by `owned`.
 */
export function shelfOf(files: readonly NotebookRow[], owned: Owned = {}): Record<string, Held> {
  const held = new Map<string, NotebookRow[]>([["", []]]);
  const put = (row: NotebookRow) => {
    const path = decodeURIComponent(row.address);
    const above = path.slice(0, Math.max(0, path.lastIndexOf("/")));
    const rows = held.get(above) ?? [];
    if (!held.has(above)) {
      held.set(above, rows);
      put(folderRow(above, owned[above]));
    }
    rows.push(row);
  };
  for (const row of files) put(row);
  return Object.fromEntries(
    [...held].map(([path, rows]) => {
      const { project = null, task = null } = owned[path] ?? {};
      const sorted = rows.toSorted((a, b) => isFile(a) - isFile(b));
      return [path, { rows: sorted, of: { project, task } }];
    }),
  );
}
