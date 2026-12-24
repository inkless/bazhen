import { type RoleDefinition, RolesResponse } from "@bazhen/protocol/web";
import type { Client } from "../client/client.ts";

/** The roles the daemon has, or why they can't be read. */
export type Roles =
  | { readonly status: "loading" }
  | { readonly status: "ready"; readonly roles: readonly RoleDefinition[] }
  | { readonly status: "failed"; readonly error: unknown };

/** The one read of the roles the page has, for all that draws them. */
export interface RolesStore {
  /** The roles as last read: the same object until they change. */
  readonly current: () => Roles;
  /** Calls `wake` on each change, until the returned stop. */
  readonly watch: (wake: () => void) => () => void;
  /**
   * Reads them again, in place of a read still under way. Roles read before stay until others are,
   * so they stay if it fails.
   */
  readonly read: () => void;
  /** Stops a read under way. */
  readonly dispose: () => void;
}

const LOADING: Roles = { status: "loading" };

/** The roles read over `client`, from `first` on. */
export function createRoles(client: Client, first: Roles = LOADING): RolesStore {
  let state = first;
  let reading: AbortController | null = null;
  const wakes = new Set<() => void>();
  const set = (next: Roles) => {
    if (JSON.stringify(next) === JSON.stringify(state)) return;
    state = next;
    for (const wake of wakes) wake();
  };
  return {
    current: () => state,
    watch(wake) {
      wakes.add(wake);
      return () => {
        wakes.delete(wake);
      };
    },
    read() {
      reading?.abort();
      const asking = new AbortController();
      reading = asking;
      if (state.status === "failed") set(LOADING);
      client.get("/v1/roles", RolesResponse, { signal: asking.signal }).then(
        ({ roles }) => {
          if (!asking.signal.aborted) set({ status: "ready", roles });
        },
        (error: unknown) => {
          if (!asking.signal.aborted && state.status !== "ready") set({ status: "failed", error });
        },
      );
    },
    dispose() {
      reading?.abort();
      wakes.clear();
    },
  };
}
