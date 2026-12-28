import type { Client } from "../client/client.ts";
import type { Unpaired } from "../client/pass.ts";

/**
 * How the page stands with the daemon. `link`: `connecting` until the client first says whether
 * the views socket opened; `unreached` if its first try failed, so the page has heard nothing of
 * the daemon yet; `up` once it opens; `down` when it drops, while the page shows what the daemon
 * last said; `unpaired` once the daemon refuses this browser, until a socket opens again, or it
 * pairs, which is `connecting` once more. `stillRefused`: it is unpaired though its last code was
 * taken, so another code won't help by itself. `unpairedAs`: why it is unpaired, as far as this page
 * knows. `anotherBuild`: the daemon speaks another protocol than this page, as its health last
 * answered. `newPage`: the build of the page the daemon serves, where this one is out of date, as its
 * health last answered. `checking`: how the link was before the socket just opened, until the
 * daemon's health has said what it serves; null at any other time. `served`: the address the daemon
 * serves the app at on its own computer, once its health said it. `computer`: what the person calls
 * the daemon's computer, as its health last answered; null where they don't say.
 */
export interface Connection {
  readonly link: "connecting" | "unreached" | "up" | "down" | "unpaired";
  readonly stillRefused: boolean;
  readonly unpairedAs: Unpaired;
  readonly anotherBuild: boolean;
  readonly newPage: string | null;
  readonly checking: "unreached" | "down" | null;
  readonly served: string | null;
  readonly computer: string | null;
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
    unpairedAs: "new",
    anotherBuild: false,
    newPage: null,
    checking: null,
    served: null,
    computer: null,
  };
  /** Whether a code was taken since a socket last opened. */
  let codeTaken = false;
  const wakes = new Set<() => void>();
  const set = (next: Partial<Connection>) => {
    const changed = { ...state, ...next };
    if (
      changed.link === state.link &&
      changed.stillRefused === state.stillRefused &&
      changed.unpairedAs === state.unpairedAs &&
      changed.anotherBuild === state.anotherBuild &&
      changed.newPage === state.newPage &&
      changed.checking === state.checking &&
      changed.served === state.served &&
      changed.computer === state.computer
    )
      return;
    state = changed;
    for (const wake of wakes) wake();
  };
  const unlisten = [
    client.onUp(() => {
      codeTaken = false;
      const checking = state.link === "down" || state.link === "unreached" ? state.link : null;
      set({ link: "up", stillRefused: false, checking });
    }),
    client.onDown(() => set({ ...downFrom(state.link), checking: null })),
    client.onUnpaired((unpairedAs) =>
      set({ link: "unpaired", stillRefused: codeTaken, unpairedAs }),
    ),
    client.onPaired(() => {
      codeTaken = true;
      if (state.link === "unpaired") set({ link: "connecting", stillRefused: false });
    }),
    client.onAnotherBuild((anotherBuild) => set({ anotherBuild })),
    client.onNewPage((newPage) => set({ newPage })),
    client.onChecked(() => set({ checking: null })),
    client.onServed((served) => set({ served })),
    client.onComputer((computer) => set({ computer })),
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
