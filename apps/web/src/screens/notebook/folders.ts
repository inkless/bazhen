import type { FolderFile, NotebookFolder } from "../../subjects/task-files.ts";
import { laterFirst, newest, writtenAt } from "../../subjects/notebook.ts";

/** Which folders are shown: every one, those of the project of that name, or those in none. */
export type Picked = "all" | "none" | { readonly project: string };

/** The most files a search shows. */
export const MOST_FOUND = 100;

const isIn = ({ project }: NotebookFolder, picked: Picked) =>
  picked === "all" || project === (picked === "none" ? null : picked.project);

/** Whether `folder` is a project's own, which every agent in the project reads. */
export const isOwn = ({ project, below }: NotebookFolder): boolean =>
  project !== null && below === "";

/** Those of `folders` that are `picked`, by their newest file; one project's own comes first. */
export function shownOf(
  folders: readonly NotebookFolder[],
  picked: Picked,
  now: number,
): NotebookFolder[] {
  const at = new Map(
    folders.map((folder) => {
      const [first] = newest(folder.files, now);
      return [folder, first === undefined ? Number.NEGATIVE_INFINITY : writtenAt(first, now)];
    }),
  );
  const time = (folder: NotebookFolder) => at.get(folder) ?? Number.NEGATIVE_INFINITY;
  const isFirst = (folder: NotebookFolder) => typeof picked === "object" && isOwn(folder);
  return folders
    .filter((folder) => isIn(folder, picked))
    .toSorted((a, b) => Number(isFirst(b)) - Number(isFirst(a)) || laterFirst(time(a), time(b)));
}

/** What was found: each folder with its files that were, and whether there are more than those. */
export type Found = {
  readonly folders: readonly { readonly folder: NotebookFolder; readonly files: FolderFile[] }[];
  readonly isCut: boolean;
};

/** The files of `folders` with `query` in their path there, in capitals or not, old versions last. */
export function found(folders: readonly NotebookFolder[], query: string, now: number): Found {
  const wanted = query.trim().toLowerCase();
  let left = MOST_FOUND;
  let isCut = false;
  const hits = folders.flatMap((folder) => {
    const all = folder.files.filter(({ path }) => path.toLowerCase().includes(wanted));
    const files = [...newest(all, now), ...all.filter(({ kept }) => kept)].slice(0, left);
    isCut ||= files.length < all.length;
    left -= files.length;
    return files.length === 0 ? [] : [{ folder, files }];
  });
  return { folders: hits, isCut };
}

/** The projects that `folders` are in, those of `known` first and in its order, then by name. */
export function projectsOf(
  folders: readonly NotebookFolder[],
  known: readonly string[],
): readonly string[] {
  const others = new Set(folders.flatMap(({ project }) => project ?? []));
  for (const name of known) others.delete(name);
  return [...known, ...[...others].toSorted((a, b) => a.localeCompare(b))];
}
