import type { ReactNode } from "react";
import type { DockPosition } from "./ShellDock.tsx";
import "./dock.css";

export type DockedRoomProps = {
  /** The dock, or null while it is hidden. */
  dock: ReactNode;
  position: DockPosition;
  expanded: boolean;
  children: ReactNode;
};

/** An agent's terminal and its dock, under it, or beside it where both have the width. */
export const DockedRoom = ({ dock, position, expanded, children }: DockedRoomProps) => (
  <div className="docked-room">
    <div className="docked-room-panes" data-position={position} data-expanded={expanded}>
      <div className="docked-room-main">{children}</div>
      {dock}
    </div>
  </div>
);
