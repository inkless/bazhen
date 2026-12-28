import { useRef, useState } from "react";
import { useMove } from "react-aria/useMove";

/** How far an arrow key moves the edge, in px. */
const KEY_STEP = 16;

export type ResizeEdgeProps = {
  label: string;
  /** Whether it is the region's start or end edge, dragged sideways, or its top one, dragged up and down. */
  side?: "start" | "end" | "top";
  /** The size of the region, in px, and the least and the most it can have. */
  size: number;
  least: number;
  most: number;
  /** Called once with the new size: as the edge is let go, or the arrow key that moved it is. */
  onResize: (size: number) => void;
  /** Called on a double click. */
  onReset: () => void;
};

/**
 * The edge at the start, the end or the top of a region, dragged or moved with the arrow keys to make
 * that larger. Only its line moves on the way, so that what is slow to draw at another size is drawn at
 * the last alone. The region is its containing block.
 */
export function ResizeEdge({
  label,
  side = "start",
  size,
  least,
  most,
  onResize,
  onReset,
}: ResizeEdgeProps) {
  const [moved, setMoved] = useState<number | null>(null);
  /** Where the pointer has it, which may be past what it can have; null while it isn't moved. */
  const asked = useRef<number | null>(null);
  const within = (wanted: number) => Math.round(Math.min(Math.max(wanted, least), most));
  const finish = () => {
    if (asked.current === null) return;
    const next = within(asked.current);
    asked.current = null;
    setMoved(null);
    if (next !== size) onResize(next);
  };
  const { moveProps } = useMove({
    onMove({ deltaX, deltaY, pointerType }) {
      const from = asked.current ?? size;
      const by = side === "top" ? deltaY : side === "end" ? -deltaX : deltaX;
      const isKey = pointerType === "keyboard";
      asked.current = isKey ? within(from - by * KEY_STEP) : from - by;
      setMoved(within(asked.current));
    },
    onMoveEnd({ pointerType }) {
      if (pointerType !== "keyboard") finish();
    },
  });
  const shown = moved ?? size;
  const line = `${side === "end" ? shown - size : size - shown}px`;
  return (
    <div
      {...moveProps}
      role="separator"
      aria-orientation={side === "top" ? "horizontal" : "vertical"}
      aria-label={label}
      aria-valuenow={shown}
      aria-valuemin={least}
      aria-valuemax={most}
      tabIndex={0}
      className="resize-edge"
      data-side={side}
      data-moving={moved === null ? undefined : ""}
      // A drag leaves focus where the person types.
      onMouseDown={(event) => event.preventDefault()}
      onKeyUp={finish}
      onBlur={finish}
      onDoubleClick={onReset}
    >
      <span className="resize-edge-line" style={{ translate: side === "top" ? `0 ${line}` : line }}>
        <span className="resize-edge-grip" />
      </span>
    </div>
  );
}
