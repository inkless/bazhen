import {
  createContext,
  type ReactNode,
  use,
  useCallback,
  useState,
  useSyncExternalStore,
} from "react";
import { LineContext } from "./ScreenLine.tsx";

/** The room under a terminal's line, for the terminal and its panels; null where there is no such room. */
export const RoomContext = createContext<HTMLElement | null>(null);

/** Whether that room is at least `least` px wide. */
export function useHasRoom(least: number): boolean {
  const room = use(RoomContext);
  const watch = useCallback(
    (wake: () => void) => {
      if (room === null) return () => undefined;
      const observer = new ResizeObserver(wake);
      observer.observe(room);
      return () => observer.disconnect();
    },
    [room],
  );
  return useSyncExternalStore(watch, () => room !== null && room.clientWidth >= least);
}

export type PanelRoomProps = {
  /** Whether the screen has a line; without one it has the line's place too. */
  hasLine: boolean;
  /** Details, while they are shown. */
  details?: ReactNode;
  children?: ReactNode;
};

/** A screen under its terminal's line, and in one grid with it the panel at its right. */
export function PanelRoom({ hasLine, details, children }: PanelRoomProps) {
  const [line, setLine] = useState<HTMLElement | null>(null);
  const [room, setRoom] = useState<HTMLElement | null>(null);
  return (
    <>
      <div ref={setLine} className="bz-shell-line" hidden={!hasLine} />
      <div ref={setRoom} className="bz-shell-under-line">
        {/* Before the screen, as Tab goes on from their button, and a terminal keeps Tab. */}
        {details}
        <div className="bz-shell-screen">
          <LineContext value={line}>
            <RoomContext value={room}>{children}</RoomContext>
          </LineContext>
        </div>
      </div>
    </>
  );
}
