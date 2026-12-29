import { PageTree } from "@bazhen/web-ui/PageTree.tsx";
import { useCallback, useEffect } from "react";
import { useGoTo } from "../../shell/router.tsx";
import { parseRoute, pathOf } from "../../shell/routes.ts";
import { folderOfAction } from "./tree.ts";
import type { LiveTree } from "./use-tree.ts";

export type NotebookTreeProps = {
  tree: LiveTree;
  label: string;
  /** The page that is open, by its path in the notebook. */
  place?: string;
  open: ReadonlySet<string>;
  onOpenChange: (open: ReadonlySet<string>) => void;
};

/** Folders and files of the notebook, the page that is open marked and brought into sight. */
export function NotebookTree({
  tree: { rows, isRead, gone, showMore },
  place,
  ...shown
}: NotebookTreeProps) {
  const goTo = useGoTo();
  const onGo = useCallback(
    (href: string) => {
      const to = parseRoute(href);
      if (to !== undefined) goTo(to);
    },
    [goTo],
  );
  const { open, onOpenChange } = shown;
  // One that comes back later is closed, as any new one is.
  useEffect(() => {
    if (gone.length > 0) onOpenChange(new Set([...open].filter((id) => !gone.includes(id))));
  }, [gone, open, onOpenChange]);
  return (
    <PageTree
      {...shown}
      rows={rows}
      current={place === undefined ? null : pathOf({ name: "notebook-file", path: place })}
      isAtCurrent={isRead}
      onGo={onGo}
      onAction={(id) => showMore(folderOfAction(id))}
    />
  );
}
