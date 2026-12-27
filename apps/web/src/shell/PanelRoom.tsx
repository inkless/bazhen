import { type ReactNode, useState } from "react";
import { type Room, RoomContext, usePanelRoomStyle } from "./right-panel.tsx";
import { LineContext } from "./ScreenLine.tsx";

export type PanelRoomProps = {
  /** Its element is one this fills, there before it, so that a terminal is drawn once, at its width. */
  room: Room;
  /** Whether the screen has a line; without one it has the line's place too. */
  hasLine: boolean;
  /** Details, while they are shown. */
  details?: ReactNode;
  children?: ReactNode;
};

/** A screen under its terminal's line, and in one grid with it the panel at its right. */
export function PanelRoom({ room, hasLine, details, children }: PanelRoomProps) {
  const [line, setLine] = useState<HTMLElement | null>(null);
  return (
    <RoomContext value={room}>
      <div ref={setLine} className="bz-shell-line" hidden={!hasLine} />
      <div className="bz-shell-under-line" style={usePanelRoomStyle(room)}>
        {/* Before the screen, as Tab goes on from their button, and a terminal keeps Tab. */}
        {details}
        <div className="bz-shell-screen">
          <LineContext value={line}>{children}</LineContext>
        </div>
      </div>
    </RoomContext>
  );
}
