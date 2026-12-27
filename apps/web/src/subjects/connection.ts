import { useCallback, useSyncExternalStore } from "react";
import type { Connection } from "../store/connection.ts";
import { useStores } from "../store/hooks.ts";

export type { Connection };
/** Why the daemon refuses this browser. */
export type Unpaired = Connection["unpairedAs"];

/**
 * What to do about a daemon of another build. The page can't tell which of the two is older: a
 * reload mends an old page, but gets an old daemon's page as new as this one.
 */
export const ANOTHER_BUILD_STEPS =
  "Reload. If this comes back, run bazhen stop, then bazhen start, on Bazhen's computer. " +
  "Agents keep running.";

/** How the page stands with the daemon, rendering again each time that changes. */
export function useConnection(): Connection {
  const { connection } = useStores();
  const subscribe = useCallback((wake: () => void) => connection.watch(wake), [connection]);
  return useSyncExternalStore(subscribe, () => connection.current());
}
