import { useSyncExternalStore } from "react";
import { useStores } from "../store/hooks.ts";
import { type RightPanel, standing } from "../store/panels.ts";

/** What stands at the right of the terminals, for every agent and shell, and what changes it. */
export function usePanels() {
  const { panels } = useStores();
  const state = useSyncExternalStore(panels.watch, panels.current);
  return { ...panels, ...state };
}

/** Where `panel` stands, given whether it has room beside the terminal, and what changes that. */
export function usePanel(panel: RightPanel, hasRoom: boolean) {
  const { over, right, ...panels } = usePanels();
  const { isShown, isFull } = standing({ over, right }, panel, hasRoom);
  return {
    isShown,
    isFull,
    /** Whether any panel at the right has the whole room. */
    isRoomFilled: over === "full",
    open: () => panels.open(panel, hasRoom),
    close: panels.close,
    /** Gives it the whole room, or its own size back. */
    resize: () => (isFull ? panels.open(panel, hasRoom) : panels.fill()),
    uncover: panels.uncover,
  };
}
