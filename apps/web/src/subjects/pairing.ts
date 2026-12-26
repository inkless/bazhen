import { useCallback, useEffect, useState } from "react";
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

/** How long the desktop app has to pair its window by itself before the window asks for a code. */
export const DESKTOP_PAIRS_MS = 3_000;

/**
 * Whether to ask the person for a code now: at once in a browser, and in the desktop app's window
 * once the app had its time to pair it.
 */
export function useAsksForCode(isDesktop: boolean): boolean {
  const { client } = useStores();
  const [asks, setAsks] = useState(!isDesktop);
  useEffect(() => {
    if (asks) return undefined;
    // The app pairs in a moment. Only a socket that opens says so, and by now one may be open
    // already, or wait long between its tries.
    client.tryNow();
    const timer = setTimeout(() => setAsks(true), DESKTOP_PAIRS_MS);
    return () => clearTimeout(timer);
  }, [asks, client]);
  return asks;
}
