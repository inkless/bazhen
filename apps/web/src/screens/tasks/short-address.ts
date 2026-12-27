import { useEffect } from "react";
import { navigate } from "../../shell/router.tsx";
import type { useTask } from "../../subjects/task.ts";

/**
 * Turns the address of `task` into the one by its short id, where `id` isn't that already. Says
 * whether it is about to.
 */
export function useShortAddress(
  id: string,
  task: ReturnType<typeof useTask>,
  { at }: { at?: "files" | undefined } = {},
): boolean {
  const shortId = (task.status === "loading" ? null : task.data?.card?.shortId) ?? id;
  const isElsewhere = shortId !== id;
  useEffect(() => {
    if (!isElsewhere) return;
    navigate({ name: "task", id: shortId, ...(at && { at }) }, { replace: true });
  }, [isElsewhere, shortId, at]);
  return isElsewhere;
}
