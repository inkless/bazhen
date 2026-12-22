import { useState } from "react";
import { useRailPointed } from "../../shell/RailLists.tsx";
import type { ShellGroup } from "./folders.ts";

/**
 * `now` in the places `held` has: each shell held says what it says now, and one that came waits.
 * One gone from a `complete` list is closed; one gone from a cut list stays as last known.
 */
export function inPlace(
  now: readonly ShellGroup[],
  held: readonly ShellGroup[],
  complete: boolean,
): readonly ShellGroup[] {
  const open = new Map(now.flatMap(({ shells }) => shells.map((shell) => [shell.id, shell])));
  return held.map((group) => ({
    ...group,
    shells: group.shells.map(
      (was) => open.get(was.id) ?? (complete ? { ...was, state: "closed" as const } : was),
    ),
  }));
}

const orderOf = (groups: readonly ShellGroup[]) =>
  JSON.stringify(groups.map(({ id, shells }) => [id, shells.map((shell) => shell.id)]));

/**
 * `now` with its order held while a pointer is over the rail. `passNext` lets the next change
 * through, for what the person asked for in the list itself.
 */
export function useHeldGroups(now: readonly ShellGroup[], complete: boolean) {
  const pointed = useRailPointed();
  const [held, setHeld] = useState<readonly ShellGroup[] | null>(null);
  const [passing, setPassing] = useState(false);
  if (pointed && held === null) setHeld(now);
  if (!pointed && held !== null) setHeld(null);
  if (!pointed && passing) setPassing(false);
  if (pointed && held !== null && passing && orderOf(held) !== orderOf(now)) {
    setHeld(now);
    setPassing(false);
  }
  return {
    groups: pointed && held !== null ? inPlace(now, held, complete) : now,
    passNext: () => {
      if (!pointed) return;
      setHeld(now);
      setPassing(true);
    },
  };
}
