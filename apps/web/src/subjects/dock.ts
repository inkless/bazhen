import { useCallback, useSyncExternalStore } from "react";
import { useStores } from "../store/hooks.ts";

const NONE: readonly string[] = [];

/** The shells last picked beside the agent of `agentId`, the latest first, and one awaited there. */
export function useDock(agentId: string) {
  const { dock } = useStores();
  const { picks, awaited } = useSyncExternalStore(dock.watch, dock.current);
  const pick = useCallback((id: string | null) => dock.pick(agentId, id), [dock, agentId]);
  return {
    picks: picks.get(agentId) ?? NONE,
    pick,
    awaited: awaited?.agentId === agentId ? awaited : null,
    settle: dock.settle,
  };
}

/** Picks a shell of an agent's to be shown in its room, wherever the page is now. */
export const useAwaitShell = () => useStores().dock.await;
