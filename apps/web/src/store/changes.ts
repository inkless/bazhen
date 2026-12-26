import { AgentChangesResponse } from "@bazhen/protocol/web";
import type { Client } from "../client/client.ts";

/**
 * Where an agent's changes show: nowhere, beside its terminal, or in the terminal's place: as asked
 * for ("full"), or only until there is the room beside it ("cramped").
 */
export type ChangesShown = "hidden" | "half" | "full" | "cramped";

/** An agent's changes on this page. */
export interface ChangesState {
  readonly shown: ChangesShown;
  /** What was last read, or null for nothing yet; the same object for as long as it says the same. */
  readonly data: AgentChangesResponse | null;
  /** Why the last read failed; null if it didn't. */
  readonly failure: string | null;
  readonly isReading: boolean;
}

export const NO_CHANGES: ChangesState = {
  shown: "hidden",
  data: null,
  failure: null,
  isReading: false,
};

/** Each agent's changes, once they have been asked for: whether they show, and what was read. */
export interface ChangesStore {
  /** By the agent's id. */
  readonly current: () => ReadonlyMap<string, ChangesState>;
  readonly show: (agentId: string, shown: ChangesShown) => void;
  /** Reads them, in place of a read still under way. */
  readonly read: (agentId: string) => void;
  /** Calls `wake` on each change, until the returned stop. */
  readonly watch: (wake: () => void) => () => void;
}

/** One for the whole page, so that an agent's changes stay open while another agent is looked at. */
export function createChanges(client: Pick<Client, "get">): ChangesStore {
  let state: ReadonlyMap<string, ChangesState> = new Map();
  const wakes = new Set<() => void>();
  const readings = new Map<string, AbortController>();
  const change = (agentId: string, part: Partial<ChangesState>) => {
    state = new Map(state).set(agentId, { ...(state.get(agentId) ?? NO_CHANGES), ...part });
    for (const wake of wakes) wake();
  };
  return {
    current: () => state,
    show: (agentId, shown) => change(agentId, { shown }),
    read(agentId) {
      readings.get(agentId)?.abort();
      const reading = new AbortController();
      readings.set(agentId, reading);
      const { signal } = reading;
      change(agentId, { isReading: true });
      const land = (part: Partial<ChangesState>) => {
        if (!signal.aborted) change(agentId, { ...part, isReading: false });
      };
      const path = `/v1/agents/${encodeURIComponent(agentId)}/changes`;
      client.get(path, AgentChangesResponse, { signal }).then(
        (data) => {
          const before = state.get(agentId)?.data ?? null;
          const isSame = JSON.stringify(before) === JSON.stringify(data);
          land({ data: isSame ? before : data, failure: null });
        },
        (error: unknown) =>
          land({ failure: error instanceof Error ? error.message : "It can't be read." }),
      );
    },
    watch(wake) {
      wakes.add(wake);
      return () => {
        wakes.delete(wake);
      };
    },
  };
}
