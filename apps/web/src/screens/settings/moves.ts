/** A project put before another, or last, as asked of the daemon. */
export interface Move {
  readonly id: string;
  readonly before: string | null;
  readonly key: string;
  /** Whether the daemon has answered, so the next order it sends holds it. */
  readonly isSettled: boolean;
}

interface Placed {
  readonly id: string;
}

/** `rows` once `moves` are done in turn: one of or before a row that has gone does nothing. */
export function orderAfter<Row extends Placed>(
  rows: readonly Row[],
  moves: readonly Pick<Move, "id" | "before">[],
): readonly Row[] {
  return moves.reduce((order, { id, before }) => {
    const moved = order.filter((row) => row.id === id);
    const rest = order.filter((row) => row.id !== id);
    const at = before === null ? rest.length : rest.findIndex((row) => row.id === before);
    return at === -1 ? order : [...rest.slice(0, at), ...moved, ...rest.slice(at)];
  }, rows);
}

/** What the row of `id` goes before to be at `to` of `rows`, counted from 0; null to be last. */
export const toPlace = (rows: readonly Placed[], id: string, to: number): string | null =>
  rows.filter((row) => row.id !== id)[to]?.id ?? null;
