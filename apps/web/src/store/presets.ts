import { type PresetDefinition, PresetsResponse } from "@bazhen/protocol/web";
import type { Client } from "../client/client.ts";

/** The presets the daemon has, or why they can't be read. */
export type Presets =
  | { readonly status: "loading" }
  | {
      readonly status: "ready";
      readonly presets: readonly PresetDefinition[];
      /** The files that can't be used, and why. */
      readonly problems: PresetsResponse["problems"];
      /** The config folder. */
      readonly folder: string;
      /** The files there, beside presets, that change what agents are told. */
      readonly files: readonly string[];
    }
  | { readonly status: "failed"; readonly error: unknown };

/** The one read of the presets the page has, for all that draws them. */
export interface PresetsStore {
  /** The presets as last read: the same object until they change. */
  readonly current: () => Presets;
  /** Calls `wake` on each change, until the returned stop. */
  readonly watch: (wake: () => void) => () => void;
  /**
   * Reads them again, in place of a read still under way. Presets read before stay until others are,
   * so they stay if it fails.
   */
  readonly read: () => void;
  /** Stops a read under way. */
  readonly dispose: () => void;
}

const LOADING: Presets = { status: "loading" };

/** The presets read over `client`, from `first` on. */
export function createPresets(client: Client, first: Presets = LOADING): PresetsStore {
  let state = first;
  let reading: AbortController | null = null;
  const wakes = new Set<() => void>();
  const set = (next: Presets) => {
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
      client.get("/v1/presets", PresetsResponse, { signal: asking.signal }).then(
        ({ presets, problems, folder, files }) => {
          if (asking.signal.aborted) return;
          set({ status: "ready", presets, problems, folder, files });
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
