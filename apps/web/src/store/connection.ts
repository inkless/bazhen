import type { Client } from "../client/client.ts";

/**
 * How the page stands with the daemon. `link`: `connecting` until the client first says whether
 * the views socket opened; `up` once it has; `down` when it drops, or its first try fails, while
 * the page shows what the daemon last said, if anything; `unpaired` once the daemon refuses this browser, until a socket opens
 * again. `anotherBuild`: the daemon speaks another protocol than this page, as after an upgrade,
 * which only a reload mends, so it stays.
 */
export interface Connection {
  readonly link: "connecting" | "up" | "down" | "unpaired";
  readonly anotherBuild: boolean;
}

export interface ConnectionStore {
  /** The connection as it stands: the same object until it changes. */
  current(): Connection;
  /** Calls `wake` on each change, until the returned stop. */
  watch(wake: () => void): () => void;
  /** Stops listening to the client. */
  dispose(): void;
}

/** The connection over `client`'s word of its socket, its pairing and its build. */
export function createConnection(client: Client): ConnectionStore {
  let state: Connection = { link: client.isUp() ? "up" : "connecting", anotherBuild: false };
  const wakes = new Set<() => void>();
  const set = (next: Partial<Connection>) => {
    const changed = { ...state, ...next };
    if (changed.link === state.link && changed.anotherBuild === state.anotherBuild) return;
    state = changed;
    for (const wake of wakes) wake();
  };
  const unlisten = [
    client.onUp(() => set({ link: "up" })),
    // A socket the daemon refused closes too: that it's unpaired is the more to the point.
    client.onDown(() => set(state.link === "unpaired" ? {} : { link: "down" })),
    client.onUnpaired(() => set({ link: "unpaired" })),
    client.onAnotherBuild(() => set({ anotherBuild: true })),
  ];
  return {
    current: () => state,
    watch(wake) {
      wakes.add(wake);
      return () => {
        wakes.delete(wake);
      };
    },
    dispose() {
      for (const stop of unlisten) stop();
      wakes.clear();
    },
  };
}
