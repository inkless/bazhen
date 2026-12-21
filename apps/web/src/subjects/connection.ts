import { useCallback, useSyncExternalStore } from "react";
import type { Connection } from "../store/connection.ts";
import { useStores } from "../store/hooks.ts";

export type { Connection };

/** How the page stands with the daemon, rendering again each time that changes. */
export function useConnection(): Connection {
  const { connection } = useStores();
  const subscribe = useCallback((wake: () => void) => connection.watch(wake), [connection]);
  return useSyncExternalStore(subscribe, () => connection.current());
}
