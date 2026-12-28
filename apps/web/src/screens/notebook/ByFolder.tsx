import { ErrorState } from "@bazhen/web-ui/ErrorState.tsx";
import { Skeleton } from "@bazhen/web-ui/Skeleton.tsx";
import { type ReactNode, useCallback, useLayoutEffect, useMemo } from "react";
import type { SizeClass } from "../../shell/Shell.tsx";
import { useLevels } from "../../subjects/notebook-level.ts";
import { useNotebookView } from "../../subjects/notebook-view.ts";
import { placeOf } from "../../subjects/task-files.ts";
import { FolderRows } from "./FolderRows.tsx";
import { idOf, type Picked } from "./folders.ts";
import { NotebookTree } from "./NotebookTree.tsx";
import type { Top } from "./tree.ts";
import { useTree } from "./use-tree.ts";

export type ByFolderProps = {
  picked: Picked;
  size: SizeClass;
  /** The clock the files' ages are counted to. */
  now: number;
  /** Drawn where there is nothing at all. */
  nothing: ReactNode;
  /** Called once what was open is drawn, which has its height by then. */
  onRead: () => void;
};

const PROJECTS = ["projects"];
const NO_LEVELS: readonly string[] = [];
const NONE_OPEN: ReadonlySet<string> = new Set();

/**
 * What the folders of what is `picked` are of, null until it is known: a project's folder may have
 * another name than the project.
 */
function useTop(picked: Picked): Top | null {
  const project = typeof picked === "object" ? picked.project : null;
  const { levels } = useLevels(project === null ? NO_LEVELS : PROJECTS);
  const read = levels.get("projects");
  if (project === null) return picked === "none" ? { at: "", without: "projects" } : { at: "" };
  if (read === undefined || read.status === "reading") return null;
  const row = read.data?.rows.find((one) => one.project === project);
  return { at: row === undefined ? `projects/${project}` : placeOf(row) };
}

/** The notebook by its folders: a tree, or on a phone the rows of one folder, each with its own page. */
export function ByFolder(props: ByFolderProps) {
  const top = useTop(props.picked);
  if (top === null) return <Skeleton label="Loading the folders" />;
  return <FoldersOf key={JSON.stringify(top)} {...props} top={top} />;
}

function FoldersOf({ top, picked, size, now, nothing, onRead }: ByFolderProps & { top: Top }) {
  const isPhone = size === "compact";
  const view = useNotebookView();
  const id = idOf(picked);
  const { open: opened } = view.of(id);
  const open = useMemo(() => (isPhone ? NONE_OPEN : new Set(opened)), [isPhone, opened]);
  const { open: keep } = view;
  const onOpenChange = useCallback(
    (folders: ReadonlySet<string>) => keep(id, [...folders]),
    [keep, id],
  );
  const tree = useTree({ top, open, now });
  const { standing, isRead } = tree;
  useLayoutEffect(() => {
    if (isRead) onRead();
  }, [isRead, onRead]);
  if (standing === "reading") return <Skeleton label="Loading the folders" />;
  if (standing === "nothing") return nothing;
  if (typeof standing === "object") {
    return <ErrorState message={`Couldn't list the notebook: ${standing.why}`} />;
  }
  if (isPhone) return <FolderRows tree={tree} />;
  return (
    <div className="notebook-tree">
      <NotebookTree tree={tree} label="Folders" open={open} onOpenChange={onOpenChange} />
    </div>
  );
}
