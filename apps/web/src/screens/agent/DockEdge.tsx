import { ResizeEdge } from "@bazhen/web-ui/ResizeEdge.tsx";
import { type RefObject, useCallback, useSyncExternalStore } from "react";
import { USUAL_HEIGHT } from "../../shell/right-panel.tsx";
import { usePanels } from "../../subjects/panels.ts";
import { type LeastHeights, leastHeights } from "./dock-fit.ts";

type RoomRef = RefObject<HTMLElement | null>;

/** What `pick` makes of the height `room` has, in whole px, rendering again as that changes. */
function useOfHeight(room: RoomRef, pick: (height: number, least: LeastHeights) => number): number {
  const watch = useCallback(
    (wake: () => void) => {
      const observer = new ResizeObserver(wake);
      if (room.current !== null) observer.observe(room.current);
      return () => observer.disconnect();
    },
    [room],
  );
  return useSyncExternalStore(watch, () => {
    const element = room.current;
    return element === null ? 0 : Math.round(pick(element.clientHeight, leastHeights(element)));
  });
}

/** The edge between an agent's terminal and the dock under it in `room`, which resizes the dock. */
export function DockEdge({ room }: { room: RoomRef }) {
  const { shells, size } = usePanels();
  const least = useOfHeight(room, (_, { dock }) => dock);
  const most = useOfHeight(room, (height, { agent, dock }) => Math.max(dock, height - agent));
  const usual = useOfHeight(room, (height) => height * USUAL_HEIGHT);
  return (
    <ResizeEdge
      label="Height of Shells"
      side="top"
      size={Math.min(Math.max(shells.height ?? usual, least), most)}
      least={least}
      most={most}
      onResize={(next) => size("shells", next)}
      onReset={() => size("shells", null)}
    />
  );
}
