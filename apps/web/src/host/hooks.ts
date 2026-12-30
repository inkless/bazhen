import type { DesktopComputers, DesktopOpening } from "./desktop-bridge.ts";
import { createContext, use, useSyncExternalStore } from "react";
import type { AppComputers } from "./app-computers.ts";
import type { Host } from "./host.ts";

/** The page's host, or the fake of a test or a story. A screen used outside one throws. */
export const HostContext = createContext<Host | null>(null);

export function useHost(): Host {
  const host = use(HostContext);
  if (host === null) throw new Error("useHost was used outside a HostContext");
  return host;
}

const NEVER = () => () => undefined;
const NOTHING = () => null;

/** The version of the desktop app this page is in; null in a browser, and until the app told. */
export function useAppVersion(): string | null {
  const { computers } = useHost();
  const app = computers === "older" ? null : computers;
  return useSyncExternalStore(app?.watch ?? NEVER, app?.version ?? NOTHING);
}

/** The computers the desktop app shows, drawing again on each change; null where the page has none. */
export function useAppComputers(): {
  readonly app: AppComputers;
  /** Null until the app told. */
  readonly now: DesktopComputers | null;
  /** What the person asked for in the app that no screen has opened yet. */
  readonly asked: DesktopOpening | null;
} | null {
  const { computers } = useHost();
  const app = computers === "older" ? null : computers;
  const now = useSyncExternalStore(app?.watch ?? NEVER, app?.current ?? NOTHING);
  const asked = useSyncExternalStore(app?.watch ?? NEVER, app?.asked ?? NOTHING);
  return app === null ? null : { app, now, asked };
}
