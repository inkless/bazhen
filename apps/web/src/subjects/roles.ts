import type { AgentListRow, RoleDefinition } from "@bazhen/protocol/web";
import { useEffect, useMemo, useSyncExternalStore } from "react";
import { useStores } from "../store/hooks.ts";
import type { Roles } from "../store/roles.ts";

/** The roles the daemon has, by their keys: none while they aren't read. */
export type RoleBook = ReadonlyMap<string, RoleDefinition>;

type Labelled = Pick<AgentListRow, "labels">;

/** The key of the role an agent was started in, which the daemon labels it with; null for none. */
export const roleOf = ({ labels }: Labelled): string | null => labels["role"] ?? null;

/** The definition of an agent's role; undefined for no role, and for one there is no more. */
export const definitionOf = (agent: Labelled, book: RoleBook): RoleDefinition | undefined =>
  book.get(roleOf(agent) ?? "");

/** `agents` with those of a higher priority first, and equals as they come. */
export const byPriority = <A extends Labelled>(agents: readonly A[], book: RoleBook): A[] => {
  const priority = (agent: A) => definitionOf(agent, book)?.priority ?? 0;
  return agents.toSorted((a, b) => priority(b) - priority(a));
};

function useRead(): Roles {
  const { roles } = useStores();
  return useSyncExternalStore(roles.watch, roles.current);
}

/** The roles, read again once `isWanted`, and what reads them again. */
export function useRoles(isWanted: boolean): { read: Roles; readAgain: () => void } {
  const { roles } = useStores();
  useEffect(() => {
    if (isWanted) roles.read();
  }, [roles, isWanted]);
  return { read: useRead(), readAgain: roles.read };
}

/**
 * Keeps the roles read, so that a changed role file shows with no reload: as the daemon is reached,
 * and each time `onShown` calls the listener it is given.
 */
export function useFreshRoles(onShown: (listener: () => void) => () => void): Roles {
  const { client, roles } = useStores();
  useEffect(() => {
    if (client.isUp()) roles.read();
    const stops = [client.onUp(roles.read), onShown(roles.read)];
    return () => {
      for (const stop of stops) stop();
    };
  }, [client, roles, onShown]);
  return useRead();
}

/** The roles by key, the same map until they change. */
export function useRoleBook(): RoleBook {
  const read = useRead();
  return useMemo(
    () => new Map((read.status === "ready" ? read.roles : []).map((role) => [role.key, role])),
    [read],
  );
}
