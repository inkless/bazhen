import type { ReactNode } from "react";
import type { Typing } from "./dock-fit.ts";
import type { DockPosition } from "./ShellDock.tsx";
import "./dock.css";

export type DockedRoomProps = {
  /** The dock, or null while it is hidden. */
  dock: ReactNode;
  position: DockPosition;
  expanded: boolean;
  /** The one terminal to show while there is no room for the other. */
  only?: Typing;
  children: ReactNode;
};

/** An agent's terminal and its dock, under it, or beside it where both have the width. */
export function DockedRoom({ dock, position, expanded, only = null, children }: DockedRoomProps) {
  return (
    <div className="docked-room">
      <div
        className="docked-room-panes"
        data-position={position}
        data-expanded={expanded}
        data-only={(dock !== null && only) || undefined}
      >
        <div className="docked-room-main">{children}</div>
        {dock}
      </div>
    </div>
  );
}
