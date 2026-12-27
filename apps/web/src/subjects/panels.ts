import { useSyncExternalStore } from "react";
import { useStores } from "../store/hooks.ts";

export { LEAST_WIDTH, type RightPanel, standing } from "../store/panels.ts";

/** What stands at the right of the terminals, for every agent and shell, and what changes it. */
export function usePanels() {
  const { panels } = useStores();
  const state = useSyncExternalStore(panels.watch, panels.current);
  return { ...panels, ...state };
}
