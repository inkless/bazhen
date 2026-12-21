import type { ReactNode } from "react";
import type { Client } from "./client/client.ts";
import { HostContext } from "./host/hooks.ts";
import type { Host } from "./host/host.ts";
import { type Stores, StoresContext } from "./store/hooks.ts";
import { createViewStores } from "./store/views.ts";

/** The app over one client and one host: what it shows, and how to let its views go. */
export interface App {
  /** Hands the stores and the host to everything under it. */
  readonly Root: (props: { children?: ReactNode }) => ReactNode;
  /** Closes every view the app opened, and clears its badge, for a page or a window going away. */
  dispose(): void;
}

const log = (message: string, detail?: unknown) => console.warn(message, detail);

/**
 * Builds the stores over `client`, and hands them down with `host` through one context each: a
 * test, a story or a second window builds its own, with no state shared at module level.
 */
export function createApp(client: Client, host: Host): App {
  const views = createViewStores(client, {
    setTimeout: (run, ms) => window.setTimeout(run, ms),
    clearTimeout: (timer) => window.clearTimeout(timer),
    log,
  });
  const stores: Stores = { client, views, log };
  return {
    Root: ({ children }) => (
      <HostContext value={host}>
        <StoresContext value={stores}>{children}</StoresContext>
      </HostContext>
    ),
    dispose: () => {
      views.dispose();
      host.badge(0);
    },
  };
}
