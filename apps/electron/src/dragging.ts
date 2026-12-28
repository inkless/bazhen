/** Where a computer's tile is in the strip, from the top. */
export interface Box {
  readonly id: string;
  readonly top: number;
  readonly bottom: number;
}

/** `all` with the one at `from` at `to`, and the others in their order. */
export function movedTo<T>(all: readonly T[], from: number, to: number): T[] {
  const one = all[from];
  if (one === undefined) return [...all];
  const others = all.filter((_, at) => at !== from);
  return [...others.slice(0, to), one, ...others.slice(to)];
}

/**
 * A tile dragged up or down the strip. It takes its place while it is held, by where the others were
 * as it was taken: past the middle of one is past it. `move` is told of each new place.
 */
export function dragging(move: (id: string, to: number) => void) {
  let held: { id: string; at: number; middles: readonly number[] } | null = null;
  return {
    /** The mouse went down at `y`, with `boxes` the tiles that can be moved. */
    down(y: number, boxes: readonly Box[]) {
      const at = boxes.findIndex(({ top, bottom }) => top <= y && y <= bottom);
      const id = boxes[at]?.id;
      if (id === undefined) return;
      const middles = boxes
        .filter((box) => box.id !== id)
        .map(({ top, bottom }) => (top + bottom) / 2);
      held = { id, at, middles };
    },
    /** The mouse is at `y` now. */
    to(y: number) {
      if (held === null) return;
      const at = held.middles.filter((middle) => middle < y).length;
      if (at === held.at) return;
      held.at = at;
      move(held.id, at);
    },
    /** The mouse was let go. */
    up() {
      held = null;
    },
  };
}
