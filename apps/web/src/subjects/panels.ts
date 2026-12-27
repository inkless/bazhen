import { useSyncExternalStore } from "react";
import { useStores } from "../store/hooks.ts";

export { isAtBottom, LEAST_WIDTH, type Panel, type Place, standing } from "../store/panels.ts";

/** What stands beside the terminals, for every agent and shell, and what changes it. */
export function usePanels() {
  const { panels } = useStores();
  const state = useSyncExternalStore(panels.watch, panels.current);
  return { ...panels, ...state };
}
