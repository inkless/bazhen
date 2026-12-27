import { type FolderFile, type NotebookFolder, placeOf } from "./task-files.ts";

/** How many of a folder's files are listed before all are asked for. */
export const LATEST = 3;

/** How far ahead of this device's clock a time is still believed, as the daemon's clock is its own. */
const AHEAD_MS = 5 * 60_000;

/** When `file` was written, or before all others where its time can't be read or is yet to come. */
export function writtenAt({ modifiedAt }: FolderFile, now: number): number {
  const at = Date.parse(modifiedAt);
  return at <= now + AHEAD_MS ? at : Number.NEGATIVE_INFINITY;
}

/** `a` and `b` as `toSorted` takes them, the later first; it takes two that are both unknown for alike. */
export const laterFirst = (a: number, b: number) => b - a;

/** `files`, the newest first, and those that hold old versions of another left out. */
export const newest = (files: readonly FolderFile[], now: number): FolderFile[] =>
  files
    .filter(({ kept }) => !kept)
    .toSorted((a, b) => laterFirst(writtenAt(a, now), writtenAt(b, now)));

/** The file a folder opens at: its newest, or an old version where it has nothing else. */
export const opensAt = (files: readonly FolderFile[], now: number): FolderFile | undefined =>
  newest(files, now)[0] ?? files[0];

/** What a folder is called: its task by short id and title, or else its place in its project. */
export function calledOf(folder: NotebookFolder): {
  readonly id: string | null;
  readonly name: string;
} {
  const { task, project, below, path } = folder;
  if (task !== null)
    return { id: project === null ? null : (task.shortId ?? null), name: task.title };
  return { id: null, name: below || project || path || "Notebook" };
}

/** `folder`'s own name in one line, after its task's short id where it has one. */
export function nameOf(folder: NotebookFolder): string {
  const { id, name } = calledOf(folder);
  return id === null ? name : `${id} ${name}`;
}

/**
 * A file of the notebook as it is found by name: its place there, its path in its folder, whose that
 * is, and the short id of the task whose it is, if it is one's.
 */
export type NamedFile = {
  readonly place: string;
  readonly path: string;
  readonly folder: string;
  readonly task: string | null;
};

/** The files of `folders`, the newest first, and after them those that hold old versions of another. */
export const byAge = (folders: readonly NotebookFolder[], now: number): readonly NamedFile[] =>
  folders
    .flatMap((folder) => {
      const { project, files } = folder;
      const name = nameOf(folder);
      // Its own name first, as a narrow window cuts the end off.
      const of = [...(name === project ? [] : [name]), project ?? "No project"].join(" · ");
      const task = folder.task?.shortId ?? null;
      return files.map((file) => ({ file, of, task, at: writtenAt(file, now) }));
    })
    .toSorted((a, b) => Number(a.file.kept) - Number(b.file.kept) || laterFirst(a.at, b.at))
    .map(({ file, of, task }) => ({ place: placeOf(file), path: file.path, folder: of, task }));
