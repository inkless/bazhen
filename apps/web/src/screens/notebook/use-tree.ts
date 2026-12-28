import { useMemo, useState } from "react";
import { useLevels } from "../../subjects/notebook-level.ts";
import { isMissing } from "../agent/agent.ts";
import { since } from "../fleet/line.ts";
import { sizeOf } from "../task-files/files.ts";
import { useNotebookChoices } from "./choices.tsx";
import {
  folderId,
  foldersRead,
  note,
  standingOf,
  type Top,
  type TreeOf,
  treeRows,
} from "./tree.ts";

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
  const isRead = asked.every((path) => (levels.get(path)?.status ?? "reading") !== "reading");
  // What was open is drawn at once, as a row that came later would push those below it down, under a
  // pointer. A folder opened after that says itself that it is loading.
  const [drawn, setDrawn] = useState<Top | null>(null);
  if (isRead && drawn !== top) setDrawn(top);
  const isDrawn = isRead || drawn === top;
  const rows = useMemo(
    () =>
      isDrawn ? treeRows({ top, levels, open, place, ...(say && { say }) }) : [note(at, "Loading")],
    [isDrawn, at, top, levels, open, place, say],
  );
  const gone = useMemo(() => {
    const isGone = (path: string) => {
      const read = levels.get(path);
      return read?.status === "failed" && isMissing(read.code ?? null);
    };
    return asked.map(folderId).filter((id) => open.has(id) && isGone(id.slice(0, -1)));
  }, [asked, open, levels]);
  const standing = isDrawn ? standingOf(top, levels) : "reading";
  return { rows, standing, own: levels.get(at), isRead, gone, ...ways };
}

export type LiveTree = ReturnType<typeof useTree>;
