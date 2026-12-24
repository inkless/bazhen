import { useState } from "react";
import { type NeedRow, type NeedsYou, useHeldRows } from "../../subjects/needs-you.ts";

/** A row the screen draws: an open one, or one that closed under words not sent. */
export interface DrawnRow {
  readonly row: NeedRow;
  readonly ended: boolean;
}

/**
 * The open rows in the daemon's order, with those of `held` that are open no more each kept after
 * the row it followed in `before`, or first where none of those is left.
 */
export function placeRows(
  before: readonly string[],
  open: readonly NeedRow[],
  held: readonly NeedRow[],
): readonly NeedRow[] {
  const rows = [...open];
  const at = (id: string) => rows.findIndex((row) => row.id === id);
  const inOrder = held.toSorted((a, b) => before.indexOf(a.id) - before.indexOf(b.id));
  for (const row of inOrder) {
    if (at(row.id) >= 0) continue;
    const above = before.slice(0, Math.max(0, before.indexOf(row.id)));
    const follows = above.findLast((id) => at(id) >= 0);
    rows.splice(follows === undefined ? 0 : at(follows) + 1, 0, row);
  }
  return rows;
}

interface Drawing {
  readonly needs: NeedsYou;
  readonly held: readonly NeedRow[];
  readonly rows: readonly DrawnRow[];
}

/**
 * The rows to draw for `needs`, the same array until they change; undefined until it has loaded.
 * While more are open than the daemon shows, a row that left may only have been crowded out, so
 * none is said to have ended.
 */
export function useDrawnRows(needs: NeedsYou | undefined): readonly DrawnRow[] | undefined {
  const held = useHeldRows();
  const [last, setLast] = useState<Drawing | undefined>(undefined);
  if (needs === undefined) return undefined;
  if (last?.needs === needs && last.held === held) return last.rows;
  const allShown = needs.openCount <= needs.open.length;
  const open = new Set(needs.open.map(({ id }) => id));
  const before = last?.rows.map(({ row }) => row.id) ?? [];
  const rows = placeRows(before, needs.open, held).map((row) => ({
    row,
    ended: allShown && !open.has(row.id),
  }));
  setLast({ needs, held, rows });
  return rows;
}
