import type { ShellFacts } from "./standing.ts";

/** One shell, as the list draws it: the shells view's row. */
export type ShellLineRow = ShellFacts & {
  id: string;
  /** The agent it was opened for, or null for a standalone shell. */
  linkedAgentId: string | null;
  label: string;
  /** The folder it was opened in. */
  cwd: string;
};

/** The shells opened in one folder, by id, as the view groups them. */
export type ShellFolderRow = { id: string; shellIds: readonly string[] };

/** One folder of the list, headed by its path. */
export type ShellGroup = { id: string; path: string; shells: readonly ShellLineRow[] };

/**
 * The standalone shells by folder, in the view's order; a folder of agents' shells alone is left
 * out. The view groups by the exact `cwd` and names a folder by its last part alone, so any of its
 * shells has the path that heads it.
 */
export function standaloneGroups(
  folders: readonly ShellFolderRow[],
  shells: readonly ShellLineRow[],
): ShellGroup[] {
  const standalone = new Map(shells.filter((s) => s.linkedAgentId === null).map((s) => [s.id, s]));
  return folders.flatMap(({ id, shellIds }) => {
    const held = shellIds.flatMap((shellId) => standalone.get(shellId) ?? []);
    const first = held[0];
    return first === undefined ? [] : [{ id, path: first.cwd, shells: held }];
  });
}
