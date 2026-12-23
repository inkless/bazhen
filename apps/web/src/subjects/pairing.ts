import { useCallback } from "react";
import { useStores } from "../store/hooks.ts";

/**
 * Pairs this browser with a code, under `name`, or the daemon's own name for it when that is
 * blank. It rejects with a ProblemError; once it resolves, the connection is no longer unpaired.
 */
export function usePairing(): (code: string, name: string) => Promise<void> {
  const { client } = useStores();
  return useCallback(
    (code, name) => client.pair({ code, ...(name.trim() === "" ? {} : { name: name.trim() }) }),
    [client],
  );
}
