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

/** What tells of one event, as a document or a window does. */
export interface Events<Type extends string> {
  addEventListener(type: Type, listener: () => void): void;
  removeEventListener(type: Type, listener: () => void): void;
}

/** The page, as far as whether it is shown. */
export interface Page extends Events<"visibilitychange"> {
  readonly visibilityState: DocumentVisibilityState;
}

export function daemonKeysStore(fetch: () => Promise<KeysResponse>): DaemonKeys {
  let current: KeysResponse | null = null;
  let seen = JSON.stringify(current);
  const listeners = new Set<() => void>();
  // Reads can overlap; only the latest started may land, so an older answer never overwrites it.
  let started = 0;
  return {
    read: () => current,
    subscribe: (listener) => {
      listeners.add(listener);
      return () => void listeners.delete(listener);
    },
    refresh: async () => {
      started += 1;
      const mine = started;
      let next: KeysResponse;
      try {
        next = await fetch();
      } catch {
        // A daemon that can't be read now keeps the keys last read; the next refresh tries again.
        return;
      }
      if (mine !== started) return;
      const text = JSON.stringify(next);
      if (text === seen) return;
      seen = text;
      current = next;
      for (const listener of listeners) listener();
    },
  };
}

/**
 * Reads `keys` now, each time the page is shown again and each time its window takes focus, which
 * is when an edit to the file is looked for. Answers a function that stops it.
 */
export function watchDaemonKeys(
  keys: Pick<DaemonKeys, "refresh">,
  page: Page = document,
  focus: Events<"focus"> = window,
): () => void {
  void keys.refresh();
  const shown = () => {
    if (page.visibilityState === "visible") void keys.refresh();
  };
  const focused = () => void keys.refresh();
  page.addEventListener("visibilitychange", shown);
  focus.addEventListener("focus", focused);
  return () => {
    page.removeEventListener("visibilitychange", shown);
    focus.removeEventListener("focus", focused);
  };
}
