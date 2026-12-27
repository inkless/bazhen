import type { AgentChangesResponse, ChangedFile, RepositoryChanges } from "@bazhen/protocol/web";
import { useCallback, useEffect, useRef, useSyncExternalStore } from "react";
import { type ChangesState, NO_CHANGES } from "../store/changes.ts";
import { useStores } from "../store/hooks.ts";

export type { AgentChangesResponse, ChangedFile, ChangesState, RepositoryChanges };

/**
 * What the agent of `agentId` changed in the code. Nothing is read until it is first shown; from
 * then on it is read each time it is shown, `reload` is called, the agent stops working or the page
 * comes back to it.
 */
export function useChanges(agentId: string, isWorking: boolean, isShown: boolean) {
  const { changes } = useStores();
  const all = useSyncExternalStore(changes.watch, changes.current);
  const before = useRef<{ agentId: string; isWorking: boolean; isShown: boolean }>(undefined);
  useEffect(() => {
    const last = before.current;
    before.current = { agentId, isWorking, isShown };
    const isBack = last?.agentId !== agentId;
    const hasStopped = last?.isWorking === true && !isWorking;
    const isOpened = isShown && last?.isShown !== true;
    const isWanted = isShown || changes.current().has(agentId);
    if (isWanted && (isBack || hasStopped || isOpened)) changes.read(agentId);
  }, [changes, agentId, isWorking, isShown]);
  const reload = useCallback(() => changes.read(agentId), [changes, agentId]);
  return { ...(all.get(agentId) ?? NO_CHANGES), reload };
}
