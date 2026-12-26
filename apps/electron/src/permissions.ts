import { whereTo } from "./navigation.ts";

const ALLOWED: ReadonlySet<string> = new Set(["notifications", "clipboard-sanitized-write"]);

/** Whether a page at `asker` may use `permission` while the window is pinned to `origin`. */
export const mayUse = (permission: string, asker: string, origin: string): boolean =>
  ALLOWED.has(permission) && whereTo(asker, origin) === "window";
