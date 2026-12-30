import { useEffect, useState } from "react";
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

/** How long the pointer and the keyboard are gone before the order is let go: a slip over the edge isn't leaving. */
const LEFT_MS = 300;

/** Whether `isUsed`, or was until a moment ago; `onLeft` is called as that ends. */
function useLately(isUsed: boolean, onLeft: () => void): boolean {
  const [lately, setLately] = useState(isUsed);
  if (isUsed && !lately) setLately(true);
  useEffect(() => {
    if (isUsed || !lately) return undefined;
    const leaving = setTimeout(() => {
      onLeft();
      setLately(false);
    }, LEFT_MS);
    return () => clearTimeout(leaving);
  }, [isUsed, lately, onLeft]);
  return isUsed || lately;
}

/**
 * `now` arranged, its order held while a pointer is over the rail or `isKeyed`, the keyboard in the
 * list, and a way to take the new one. A moment after both have left it is taken by itself.
 * `unpinning` an agent, by its id, takes the order that comes once it is unpinned, as the person
 * asked for that move. `onTaking`, one function across draws, is called before a waiting order is taken.
 */
export function useHeldOrder(
  now: Fleet,
  isKeyed: boolean,
  onTaking: () => void,
): Arranged & { resort: () => void; unpinning: (id: string) => void } {
  const isPointed = useRailPointed();
  const isHeld = useLately(isPointed || isKeyed, onTaking);
  const [held, setHeld] = useState<Fleet | null>(null);
  const [unpinning, setUnpinning] = useState<string | null>(null);
  if (isHeld && held === null) setHeld(now);
  if (!isHeld && held !== null) {
    setHeld(null);
    // One refused is asked for no more.
    setUnpinning(null);
  }
  // No line was in place to hold until the first agent came.
  if (isHeld && held?.agents.length === 0 && now.agents.length > 0) setHeld(now);
  if (unpinning !== null) {
    const agent = now.agents.find(({ id }) => id === unpinning);
    if (agent?.pinned === false && held !== null) setHeld(now);
    if (agent?.pinned !== true) setUnpinning(null);
  }
  const resort = () => {
    onTaking();
    setHeld(now);
  };
  return { ...arrange(now, held), resort, unpinning: setUnpinning };
}
