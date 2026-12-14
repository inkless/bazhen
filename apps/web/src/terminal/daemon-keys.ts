import type { KeysResponse } from "@bazhen/protocol/web";

/**
 * The user's key bindings from the daemon's keys.toml, the same on every device: null until they
 * are first read, and the last read kept when a later one fails.
 */
export interface DaemonKeys {
  readonly read: () => KeysResponse | null;
  readonly subscribe: (listener: () => void) => () => void;
  /** Reads them again, telling the listeners only when they changed. */
  readonly refresh: () => Promise<void>;
}

/** The page, as far as whether it is shown. */
export interface Page {
  readonly visibilityState: DocumentVisibilityState;
  addEventListener(type: "visibilitychange", listener: () => void): void;
  removeEventListener(type: "visibilitychange", listener: () => void): void;
}

export function daemonKeysStore(fetch: () => Promise<KeysResponse>): DaemonKeys {
  let current: KeysResponse | null = null;
  let seen = JSON.stringify(current);
  const listeners = new Set<() => void>();
  return {
    read: () => current,
    subscribe: (listener) => {
      listeners.add(listener);
      return () => void listeners.delete(listener);
    },
    refresh: async () => {
      let next: KeysResponse;
      try {
        next = await fetch();
      } catch {
        return;
      }
      const text = JSON.stringify(next);
      if (text === seen) return;
      seen = text;
      current = next;
      for (const listener of listeners) listener();
    },
  };
}

/**
 * Reads `keys` now and each time the page is shown again, which is when an edit to the file is
 * looked for. Answers a function that stops it.
 */
export function watchDaemonKeys(
  keys: Pick<DaemonKeys, "refresh">,
  page: Page = document,
): () => void {
  void keys.refresh();
  const shown = () => {
    if (page.visibilityState === "visible") void keys.refresh();
  };
  page.addEventListener("visibilitychange", shown);
  return () => page.removeEventListener("visibilitychange", shown);
}
