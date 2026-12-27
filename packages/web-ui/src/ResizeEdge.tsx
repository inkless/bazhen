import { useRef, useState } from "react";
import { useMove } from "react-aria/useMove";

/** How far an arrow key moves the edge, in px. */
const KEY_STEP = 16;

export type ResizeEdgeProps = {
  label: string;
  /** The width of what is after the edge, in px, and the least and the most it can have. */
  width: number;
  least: number;
  most: number;
  /** Called once with the new width: as the edge is let go, or the arrow key that moved it is. */
  onResize: (width: number) => void;
  /** Called on a double click. */
  onReset: () => void;
};

/**
 * The edge at the start of a region, dragged or moved with the arrow keys to make that wider. Only
 * its line moves on the way, so that what is slow to draw at another width is drawn at the last
 * alone. The region is its containing block.
 */
export function ResizeEdge({ label, width, least, most, onResize, onReset }: ResizeEdgeProps) {
  const [moved, setMoved] = useState<number | null>(null);
  /** Where the pointer has it, which may be past what it can have; null while it isn't moved. */
  const asked = useRef<number | null>(null);
  const within = (wanted: number) => Math.round(Math.min(Math.max(wanted, least), most));
  const finish = () => {
    if (asked.current === null) return;
    const next = within(asked.current);
    asked.current = null;
    setMoved(null);
    if (next !== width) onResize(next);
  };
  const { moveProps } = useMove({
    onMove({ deltaX, pointerType }) {
      const from = asked.current ?? width;
      const isKey = pointerType === "keyboard";
      asked.current = isKey ? within(from - deltaX * KEY_STEP) : from - deltaX;
      setMoved(within(asked.current));
    },
    onMoveEnd({ pointerType }) {
      if (pointerType !== "keyboard") finish();
    },
  });
  const shown = moved ?? width;
  return (
    <div
      {...moveProps}
      role="separator"
      aria-orientation="vertical"
      aria-label={label}
      aria-valuenow={shown}
      aria-valuemin={least}
      aria-valuemax={most}
      tabIndex={0}
      className="resize-edge"
      data-moving={moved === null ? undefined : ""}
      // A drag leaves focus where the person types.
      onMouseDown={(event) => event.preventDefault()}
      onKeyUp={finish}
      onBlur={finish}
      onDoubleClick={onReset}
    >
      <span className="resize-edge-line" style={{ translate: `${width - shown}px` }}>
        <span className="resize-edge-grip" />
      </span>
    </div>
  );
}
