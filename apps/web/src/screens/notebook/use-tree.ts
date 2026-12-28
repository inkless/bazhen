import { useMemo } from "react";
import { useLevels } from "../../subjects/notebook-level.ts";
import { isMissing } from "../agent/agent.ts";
import { since } from "../fleet/line.ts";
import { sizeOf } from "../task-files/files.ts";
import { useNotebookChoices } from "./choices.tsx";
import { folderId, foldersRead, standingOf, type Top, type TreeOf, treeRows } from "./tree.ts";

export type TreeAsked = {
  top: Top;
  open: ReadonlySet<string>;
  /** The page that is open, by its path in the notebook. */
  place?: string | undefined;
  /** Each file's size and age by this clock, where there is the room for them. */
  now?: number | undefined;
};

/**
 * The rows of a tree, live, with how it stands, which of its open folders are gone, and what reads on
 * in one.
 */
export function useTree({ top: { at, without }, open, place, now }: TreeAsked) {
  const top = useMemo((): Top => ({ at, ...(without && { without }) }), [at, without]);
  const asked = useMemo(() => foldersRead(top, open), [top, open]);
  const { levels, ...ways } = useLevels(asked, useNotebookChoices().parts);
  const say = useMemo(
    (): TreeOf["say"] =>
      now === undefined
        ? undefined
        : ({ bytes, modifiedAt }) => `${sizeOf(bytes)} · ${since(modifiedAt, now)}`,
    [now],
  );
  const rows = useMemo(
    () => treeRows({ top, levels, open, place, ...(say && { say }) }),
    [top, levels, open, place, say],
  );
  const isRead = asked.every((path) => (levels.get(path)?.status ?? "reading") !== "reading");
  const gone = useMemo(() => {
    const isGone = (path: string) => {
      const read = levels.get(path);
      return read?.status === "failed" && isMissing(read.code ?? null);
    };
    return asked.map(folderId).filter((id) => open.has(id) && isGone(id.slice(0, -1)));
  }, [asked, open, levels]);
  return { rows, standing: standingOf(top, levels), own: levels.get(at), isRead, gone, ...ways };
}

export type LiveTree = ReturnType<typeof useTree>;
