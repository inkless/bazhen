import { createContext, use } from "react";
import type { Host } from "./host.ts";

/** The page's host, or the fake of a test or a story. A screen used outside one throws. */
export const HostContext = createContext<Host | null>(null);

export function useHost(): Host {
  const host = use(HostContext);
  if (host === null) throw new Error("useHost was used outside a HostContext");
  return host;
}
