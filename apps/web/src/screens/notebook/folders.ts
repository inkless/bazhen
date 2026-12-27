import type { NotebookFolder } from "../../subjects/task-files.ts";
import { laterFirst, newest, writtenAt } from "../../subjects/notebook.ts";

/** Which folders are shown: every one, those of the project of that name, or those in none. */
export type Picked = "all" | "none" | { readonly project: string };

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

/** Every project with a folder in the notebook, and the one `picked`, as what may be picked: those of
 * `known`, null for no project, in its order, then the others by name. */
export function projectsOf(
  folders: readonly NotebookFolder[],
  known: readonly (string | null)[],
  picked: Picked,
): readonly Exclude<Picked, "all">[] {
  const some = new Set(folders.map(({ project }) => project));
  if (picked !== "all") some.add(picked === "none" ? null : picked.project);
  const others = [...some].filter((name) => name !== null && !known.includes(name));
  const last = known.includes(null) ? [] : [null];
  return [...known, ...others.toSorted((a, b) => (a ?? "").localeCompare(b ?? "")), ...last]
    .filter((name) => some.has(name))
    .map((project) => (project === null ? "none" : { project }));
}
