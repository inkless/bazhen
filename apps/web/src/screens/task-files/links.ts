import type { Route } from "../../shell/routes.ts";

/** A file by its path in the notebook, and whether it holds old versions of another. */
type Listed = readonly [path: string, isKept: boolean];

const folderOf = (path: string) => path.slice(0, path.lastIndexOf("/") + 1);

/**
 * Where a link in a file of a folder leads, by its path in the notebook, `files` being the folder's.
 * One to a file that would be among them if it were there leads nowhere, as does one to a folder;
 * where a file further off is one, its own page says.
 */
export function linksOf(files: readonly Listed[], mayBeMore: boolean) {
  const paths = new Set(files.map(([path]) => path));
  const folders = new Set(files.flatMap(([path, isKept]) => (isKept ? [] : [folderOf(path)])));
  const has = (path: string) => paths.has(path);
  const isFolder = (path: string) =>
    path === "" || [...paths].some((one) => one.startsWith(`${path}/`));
  const routeTo = (path: string): Route | undefined => {
    const isNone = !mayBeMore && folders.has(folderOf(path));
    if (!has(path) && (isNone || isFolder(path))) return undefined;
    return { name: "notebook-file", path };
  };
  return { has, routeTo };
}
