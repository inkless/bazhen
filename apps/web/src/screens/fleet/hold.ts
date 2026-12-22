import { useState } from "react";
import { useRailPointed } from "../../shell/RailLists.tsx";
import type { AgentListGroup } from "../../subjects/fleet.ts";
import type { FleetRow } from "./line.ts";

type Group = Pick<AgentListGroup, "id" | "project" | "agentIds">;

/** The agents of a list: the live by group, and the ended. */
export type Fleet = {
  readonly groups: readonly Group[];
  readonly agents: readonly FleetRow[];
  /** Whether `agents` are all that are live, so that one not among them has ended. */
  readonly complete: boolean;
  readonly ended: readonly FleetRow[];
};

type Project = Pick<Group, "id" | "project"> & { readonly lines: readonly FleetRow[] };

/** How a list draws a fleet, and how many agents aren't yet where they belong in it. */
export type Arranged = {
  readonly projects: readonly Project[];
  readonly ended: readonly FleetRow[];
  readonly updates: number;
};

const byId = (rows: readonly FleetRow[]) => new Map(rows.map((row) => [row.id, row]));

/** The groups with their agents' rows as `row` gives them, leaving out a group with none. */
const projectsOf = (groups: readonly Group[], row: (id: string) => FleetRow | undefined) =>
  groups
    .map(({ id, project, agentIds }) => ({
      id,
      project,
      lines: agentIds.flatMap((one) => row(one) ?? []),
    }))
    .filter(({ lines }) => lines.length > 0);

/** Each line's place: the group it is in and its agent. */
const placesOf = (projects: readonly Project[]) =>
  projects.flatMap(({ id, lines }) => lines.map((line) => `${id} ${line.id}`));

/** The most of `places` that keep their order in `now`: a longest increasing run of positions. */
function settled(places: readonly string[], now: readonly string[]): number {
  const at = new Map(now.map((place, i) => [place, i]));
  const ends: number[] = [];
  for (const position of places.flatMap((place) => at.get(place) ?? [])) {
    const found = ends.findIndex((end) => end >= position);
    ends[found === -1 ? ends.length : found] = position;
  }
  return ends.length;
}

/** How many agents came, went or moved between two orders, one that moved counting once. */
export function changesBetween(before: readonly string[], now: readonly string[]): number {
  const kept = new Set(now);
  const both = before.filter((place) => kept.has(place)).length;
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
  const current = projectsOf(now.groups, (id) => live.get(id));
  if (held === null) return { projects: current, ended: now.ended, updates: 0 };
  const past = byId(now.ended);
  const was = byId(held.agents);
  const gone = (id: string) => {
    const row = was.get(id);
    return row !== undefined && now.complete ? { ...row, state: "ended" as const } : row;
  };
  const projects = projectsOf(held.groups, (id) => live.get(id) ?? past.get(id) ?? gone(id));
  const drawn = new Set(projects.flatMap(({ lines }) => lines.map((line) => line.id)));
  const wasPast = byId(held.ended);
  const last = now.ended.findLastIndex((row) => wasPast.has(row.id));
  const ended = [
    ...held.ended.filter((row) => !drawn.has(row.id)).map((row) => past.get(row.id) ?? row),
    ...now.ended.slice(last + 1).filter((row) => !drawn.has(row.id)),
  ];
  for (const row of ended) drawn.add(row.id);
  const waiting = now.ended.filter((row) => !drawn.has(row.id)).length;
  const updates = changesBetween(placesOf(projects), placesOf(current)) + waiting;
  return { projects, ended, updates };
}

/** The order of `fleet`, as text two orders are compared by. */
const orderOf = ({ groups, ended }: Fleet) =>
  JSON.stringify([groups.map(({ id, agentIds }) => [id, agentIds]), ended.map(({ id }) => id)]);

/**
 * `now` arranged, its order held while a pointer is over the rail, and a way to take the new one.
 * The pointer leaving moves nothing: an order that waits then is taken at the next change of it.
 */
export function useHeldOrder(now: Fleet): Arranged & { resort: () => void } {
  const pointed = useRailPointed();
  const [held, setHeld] = useState<Fleet | null>(null);
  /** The order there was as the pointer left. */
  const [left, setLeft] = useState<string | null>(null);
  const arranged = arrange(now, held);
  if (pointed) {
    if (held === null) setHeld(now);
    if (left !== null) setLeft(null);
  } else if (held !== null) {
    if (arranged.updates === 0 || (left !== null && left !== orderOf(now))) {
      setHeld(null);
      setLeft(null);
    } else if (left === null) setLeft(orderOf(now));
  }
  // The ended agents are held from when they are first shown, and let go once they are hidden.
  if (pointed && held !== null && (held.ended.length === 0) !== (now.ended.length === 0)) {
    setHeld({ ...held, ended: now.ended });
  }
  return { ...arranged, resort: () => setHeld(now) };
}
