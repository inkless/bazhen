import type { AgentChangesResponse, ChangedFile, RepositoryChanges } from "@bazhen/protocol/web";
import { useCallback, useEffect, useRef, useSyncExternalStore } from "react";
import { type ChangesShown, type ChangesState, NO_CHANGES } from "../store/changes.ts";
import { useStores } from "../store/hooks.ts";

export type { AgentChangesResponse, ChangedFile, ChangesShown, ChangesState, RepositoryChanges };

/**
 * What the agent of `agentId` changed in the code. Nothing is read until it is first shown; from
 * then on it is read each time it is shown, `reload` is called, the agent stops working or the page
 * comes back to it.
 */
export function useChanges(agentId: string, isWorking: boolean) {
  const { changes } = useStores();
  const all = useSyncExternalStore(changes.watch, changes.current);
  const before = useRef<{ agentId: string; isWorking: boolean }>(undefined);
  useEffect(() => {
    const last = before.current;
    before.current = { agentId, isWorking };
    const isBack = last?.agentId !== agentId;
    const hasStopped = last?.isWorking === true && !isWorking;
    if ((isBack || hasStopped) && changes.current().has(agentId)) changes.read(agentId);
  }, [changes, agentId, isWorking]);
  const reload = useCallback(() => changes.read(agentId), [changes, agentId]);
  const show = useCallback(
    (shown: ChangesShown) => {
      const was = changes.current().get(agentId)?.shown ?? "hidden";
      if (was === shown) return;
      changes.show(agentId, shown);
      if (was === "hidden") changes.read(agentId);
    },
    [changes, agentId],
  );
  return { ...(all.get(agentId) ?? NO_CHANGES), show, reload };
}
