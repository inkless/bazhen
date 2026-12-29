import { useState } from "react";
import { useRailPointed } from "../../shell/RailLists.tsx";
import type { FleetRow } from "./line.ts";

/** The live agents of a list, in order. */
export type Fleet = {
  readonly agents: readonly FleetRow[];
  /** Whether no live agent is left out of `agents`, so that one gone from them has ended. */
  readonly complete: boolean;
  /** How many of the first are in a section of those pinned; none where a list has no such section. */
  readonly pinned?: number;
};

/** How a list draws a fleet, and how many agents aren't yet where they belong in it. */
export type Arranged = {
  readonly lines: readonly FleetRow[];
  /** How many of the first lines stand in the section of those pinned, whatever their pins say now. */
  readonly pinned: number;
  readonly updates: number;
};

const idsOf = (rows: readonly FleetRow[]) => rows.map(({ id }) => id);

/** The most of `ids` that keep their order in `now`: a longest increasing run of positions. */
function settled(ids: readonly string[], now: readonly string[]): number {
  const at = new Map(now.map((id, i) => [id, i]));
  const ends: number[] = [];
  for (const position of ids.flatMap((id) => at.get(id) ?? [])) {
    const found = ends.findIndex((end) => end >= position);
    ends[found === -1 ? ends.length : found] = position;
  }
  return ends.length;
}

/** How many agents came, went or moved between two orders, one that moved counting once. */
export function changesBetween(before: readonly string[], now: readonly string[]): number {
  const kept = new Set(now);
  const both = before.filter((id) => kept.has(id)).length;
  return before.length + now.length - both - settled(before, now);
}

/** The ids of those in the section of the pinned. */
const pinnedOf = ({ agents, pinned = 0 }: Fleet) => new Set(idsOf(agents.slice(0, pinned)));

/** How many agents came, went or moved from `held` to `now`, into or out of the section too. */
function updatesBetween(held: Fleet, now: Fleet): number {
  const [before, after] = [pinnedOf(held), pinnedOf(now)];
  const live = new Set(idsOf(now.agents));
  const crossed = new Set(
    idsOf(held.agents).filter((id) => live.has(id) && before.has(id) !== after.has(id)),
  );
  const stayed = ({ agents }: Fleet) => idsOf(agents).filter((id) => !crossed.has(id));
  return crossed.size + changesBetween(stayed(held), stayed(now));
}

/**
 * `now` in the places `held` has: a line that has gone stays and one that came waits, but each says
 * what it says now. One gone from a complete list has ended, which is all that is known of it; one
 * gone from a cut list may still run, so it stays as last known.
 */
export function arrange(now: Fleet, held: Fleet | null): Arranged {
  if (held === null) {
    return { lines: now.agents, pinned: now.pinned ?? 0, updates: 0 };
  }
  const live = new Map(now.agents.map((row) => [row.id, row]));
  const gone = (row: FleetRow) => (now.complete ? { ...row, state: "ended" as const } : row);
  const lines = held.agents.map((row) => live.get(row.id) ?? gone(row));
  return { lines, pinned: held.pinned ?? 0, updates: updatesBetween(held, now) };
}

/** The order of `fleet`, as text two orders are compared by. */
const orderOf = ({ agents, pinned = 0 }: Fleet) => JSON.stringify([pinned, idsOf(agents)]);

/**
 * `now` arranged, its order held while a pointer is over the rail or `isKeyed`, the keyboard in the
 * list, and a way to take the new one. Their leaving moves nothing: an order that waits then is
 * taken at the next change of it. `unpinning` an agent, by its id, takes the order that comes once
 * it is unpinned, as the person asked for that move.
 */
export function useHeldOrder(
  now: Fleet,
  isKeyed = false,
): Arranged & { resort: () => void; unpinning: (id: string) => void } {
  const isPointed = useRailPointed();
  const isUsed = isPointed || isKeyed;
  const [held, setHeld] = useState<Fleet | null>(null);
  /** The order there was as they left. */
  const [left, setLeft] = useState<string | null>(null);
  const [unpinning, setUnpinning] = useState<string | null>(null);
  const arranged = arrange(now, held);
  if (isUsed) {
    if (held === null) setHeld(now);
    if (left !== null) setLeft(null);
  } else if (held !== null) {
    if (arranged.updates === 0 || (left !== null && left !== orderOf(now))) {
      setHeld(null);
      setLeft(null);
      // One refused is asked for no more.
      setUnpinning(null);
    } else if (left === null) setLeft(orderOf(now));
  }
  // No line was in place to hold until the first agent came.
  if (isUsed && held?.agents.length === 0 && now.agents.length > 0) setHeld(now);
  if (unpinning !== null) {
    const agent = now.agents.find(({ id }) => id === unpinning);
    if (agent?.pinned === false && held !== null) setHeld(now);
    if (agent?.pinned !== true) setUnpinning(null);
  }
  return { ...arranged, resort: () => setHeld(now), unpinning: setUnpinning };
}
