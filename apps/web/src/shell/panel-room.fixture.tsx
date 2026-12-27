import { type CSSProperties, type ReactNode, useMemo, useState } from "react";
import { PanelRoom } from "./PanelRoom.tsx";
import { leastTerminal } from "./right-panel.tsx";

/** A screen in a room of its own, whose width stands for that of the shell's centre. */
export function InARoom({ style, children }: { style?: CSSProperties; children?: ReactNode }) {
  const [element, setElement] = useState<HTMLElement | null>(null);
  const room = useMemo(() => ({ element, leastTerminal: leastTerminal(14) }), [element]);
  return (
    <div
      ref={setElement}
      data-room
      style={{ display: "flex", flexDirection: "column", blockSize: "100%", ...style }}
    >
      {element !== null && (
        <PanelRoom room={room} hasLine>
          {children}
        </PanelRoom>
      )}
    </div>
  );
}
