import type { Client } from "../client/client.ts";

/**
 * How the page stands with the daemon. `link`: `connecting` until the client first says whether
 * the views socket opened; `unreached` if its first try failed, so the page has heard nothing of
 * the daemon yet; `up` once it opens; `down` when it drops, while the page shows what the daemon
 * last said; `unpaired` once the daemon refuses this browser, until a socket opens again, or it
 * pairs, which is `connecting` once more. `stillRefused`: it is unpaired though its last code was
 * taken, as when it kept no cookie, so another code won't help by itself. `anotherBuild`: the
 * daemon speaks another protocol than this page, as its health last answered. `served`: the address
 * the daemon serves the app at on its own computer, once its health said it.
 */
export interface Connection {
  readonly link: "connecting" | "unreached" | "up" | "down" | "unpaired";
  readonly stillRefused: boolean;
  readonly anotherBuild: boolean;
  readonly served: string | null;
}

export interface ConnectionStore {
  /** The connection as it stands: the same object until it changes. */
  current(): Connection;
  /** Calls `wake` on each change, until the returned stop. */
  watch(wake: () => void): () => void;
  /** Stops listening to the client. */
  dispose(): void;
}

/**
 * Where a dropped socket takes the link: nowhere once the daemon refused this browser, as a refused
 * socket closes too and that is the more to the point, and to `unreached` if it was never up.
 */
const downFrom = (link: Connection["link"]): Partial<Connection> => {
  if (link === "unpaired") return {};
  return { link: link === "connecting" ? "unreached" : "down" };
};

/** The connection over `client`'s word of its socket, its pairing and its build. */
export function createConnection(client: Client): ConnectionStore {
  let state: Connection = {
    link: client.isUp() ? "up" : "connecting",
    stillRefused: false,
    anotherBuild: false,
    served: null,
  };
  /** Whether a code was taken since a socket last opened. */
  let codeTaken = false;
  const wakes = new Set<() => void>();
  const set = (next: Partial<Connection>) => {
    const changed = { ...state, ...next };
    if (
      changed.link === state.link &&
      changed.stillRefused === state.stillRefused &&
      changed.anotherBuild === state.anotherBuild &&
      changed.served === state.served
    )
      return;
    state = changed;
    for (const wake of wakes) wake();
  };
  const unlisten = [
    client.onUp(() => {
      codeTaken = false;
      set({ link: "up", stillRefused: false });
    }),
    client.onDown(() => set(downFrom(state.link))),
    client.onUnpaired(() => set({ link: "unpaired", stillRefused: codeTaken })),
    client.onPaired(() => {
      codeTaken = true;
      if (state.link === "unpaired") set({ link: "connecting", stillRefused: false });
    }),
    client.onAnotherBuild((anotherBuild) => set({ anotherBuild })),
    client.onServed((served) => set({ served })),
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
