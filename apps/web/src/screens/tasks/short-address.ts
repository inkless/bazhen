import { useEffect } from "react";
import { navigate } from "../../shell/router.tsx";
import type { useTask } from "../../subjects/task.ts";

/**
 * Turns the address of `task`, or of the file at `path` in its folder, into the one by the task's
 * short id, where `id` isn't that already. Says whether it is about to.
 */
export function useShortAddress(
  id: string,
  task: ReturnType<typeof useTask>,
  { path, at }: { path?: string; at?: "files" | undefined } = {},
): boolean {
  const shortId = (task.status === "loading" ? null : task.data?.card?.shortId) ?? id;
  const isElsewhere = shortId !== id;
  useEffect(() => {
    if (!isElsewhere) return;
    navigate(
      path === undefined
        ? { name: "task", id: shortId, ...(at && { at }) }
        : { name: "task-file", id: shortId, path },
      { replace: true },
    );
  }, [isElsewhere, shortId, path, at]);
  return isElsewhere;
}
