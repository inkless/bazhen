import { useCallback, useSyncExternalStore } from "react";
import { useStores } from "../store/hooks.ts";

export type { DockLayout } from "../store/dock.ts";

const NONE: readonly string[] = [];

/**
 * The shells dock beside the agent of `agentId`: its layout, which every agent's shares, and the
 * shells last picked in this one, the latest first.
 */
export function useDock(agentId: string) {
  const { dock } = useStores();
  const { layout, picks, awaited } = useSyncExternalStore(dock.watch, dock.current);
  const pick = useCallback((id: string | null) => dock.pick(agentId, id), [dock, agentId]);
  return {
    layout,
    arrange: dock.arrange,
    picks: picks.get(agentId) ?? NONE,
    pick,
    awaited: awaited?.agentId === agentId ? awaited.shellId : null,
    settle: dock.settle,
  };
}

/** Picks a shell of an agent's to be shown in its room, wherever the page is now. */
export const useAwaitShell = () => useStores().dock.await;
