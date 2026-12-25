import { useState } from "react";
import { useRailPointed } from "../../shell/RailLists.tsx";
import type { FleetRow } from "./line.ts";

/** The agents of a list: the live, in order, and the ended. */
export type Fleet = {
  readonly agents: readonly FleetRow[];
  /** Whether no live agent is left out of `agents`, so that one gone from them has ended. */
  readonly complete: boolean;
  readonly ended: readonly FleetRow[];
};

/** How a list draws a fleet, and how many agents aren't yet where they belong in it. */
export type Arranged = {
  readonly live: readonly FleetRow[];
  readonly ended: readonly FleetRow[];
  readonly updates: number;
};

const byId = (rows: readonly FleetRow[]) => new Map(rows.map((row) => [row.id, row]));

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

/**
 * `now` in the places `held` has: a line that has gone stays and one that came waits, but each says
 * what it says now. One gone from a complete list has ended, which is all that is known of it unless
 * the ended are read; one gone from a cut list may still run, so it stays as last known. Ended
 * agents after the last one held are those asked for since, so they show.
 */
export function arrange(now: Fleet, held: Fleet | null): Arranged {
  const live = byId(now.agents);
  if (held === null) return { live: now.agents, ended: now.ended, updates: 0 };
  const past = byId(now.ended);
  const gone = (row: FleetRow) => (now.complete ? { ...row, state: "ended" as const } : row);
  const lines = held.agents.map((row) => live.get(row.id) ?? past.get(row.id) ?? gone(row));
  const drawn = new Set(idsOf(lines));
  const wasPast = byId(held.ended);
  const last = now.ended.findLastIndex((row) => wasPast.has(row.id));
  const ended = [
    ...held.ended.filter((row) => !drawn.has(row.id)).map((row) => past.get(row.id) ?? row),
    ...now.ended.slice(last + 1).filter((row) => !drawn.has(row.id)),
  ];
  for (const row of ended) drawn.add(row.id);
  const waiting = now.ended.filter((row) => !drawn.has(row.id)).length;
  const updates = changesBetween(idsOf(lines), idsOf(now.agents)) + waiting;
  return { live: lines, ended, updates };
}

/** The order of `fleet`, as text two orders are compared by. */
const orderOf = ({ agents, ended }: Fleet) => JSON.stringify([idsOf(agents), idsOf(ended)]);

/**
 * `now` arranged, its order held while a pointer is over the rail or `isKeyed`, the keyboard in the
 * list, and a way to take the new one. Their leaving moves nothing: an order that waits then is
 * taken at the next change of it.
 */
export function useHeldOrder(now: Fleet, isKeyed = false): Arranged & { resort: () => void } {
  const isPointed = useRailPointed();
  const isUsed = isPointed || isKeyed;
  const [held, setHeld] = useState<Fleet | null>(null);
  /** The order there was as they left. */
  const [left, setLeft] = useState<string | null>(null);
  const arranged = arrange(now, held);
  if (isUsed) {
    if (held === null) setHeld(now);
    if (left !== null) setLeft(null);
  } else if (held !== null) {
    if (arranged.updates === 0 || (left !== null && left !== orderOf(now))) {
      setHeld(null);
      setLeft(null);
    } else if (left === null) setLeft(orderOf(now));
  }
  if (isUsed && held !== null) {
    // No line was in place to hold until the first agent came.
    const agents = held.agents.length === 0 ? now.agents : held.agents;
    // The ended agents are held from when they are first shown, and let go once they are hidden.
    const isToggled = (held.ended.length === 0) !== (now.ended.length === 0);
    const ended = isToggled ? now.ended : held.ended;
    if ((held.agents.length === 0 && agents.length > 0) || isToggled) {
      setHeld({ ...held, agents, ended });
    }
  }
  return { ...arranged, resort: () => setHeld(now) };
}
