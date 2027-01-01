import type { AgentListRow, PresetDefinition } from "@bazhen/protocol/web";
import { useEffect, useMemo, useSyncExternalStore } from "react";
import { useStores } from "../store/hooks.ts";
import type { Presets } from "../store/presets.ts";

/** The presets the daemon has, by their keys: none while they aren't read. */
export type PresetBook = ReadonlyMap<string, PresetDefinition>;

/**
 * What an agent started from no preset is called, and what it is told: everywhere the app names one,
 * it takes the words from here.
 */
export const NO_PRESET = {
  standard: {
    title: "Standard",
    says: "Told how to work with your other agents, nothing more.",
    file: "prompts/bazhen.md",
  },
  minimal: {
    title: "Minimal",
    says: "A few words about Bazhen, nothing more.",
    file: "prompts/minimal.md",
  },
} as const;

type Labelled = Pick<AgentListRow, "labels">;

/** The key of the preset an agent was started from, which the daemon labels it with; null for none. */
export const presetOf = ({ labels }: Labelled): string | null => labels["preset"] ?? null;

/** The definition of an agent's preset; undefined for no preset, and for one there is no more. */
export const definitionOf = (agent: Labelled, book: PresetBook): PresetDefinition | undefined =>
  book.get(presetOf(agent) ?? "");

/** `agents` with those pinned first, each part as it comes. */
export const pinnedFirst = <A extends Pick<AgentListRow, "pinned">>(agents: readonly A[]): A[] =>
  agents.toSorted((a, b) => Number(b.pinned) - Number(a.pinned));

/** `agents` with those pinned first, in each part a higher priority first, and equals as they come. */
export const byPriority = <A extends Labelled & Pick<AgentListRow, "pinned">>(
  agents: readonly A[],
  book: PresetBook,
): A[] => {
  const priority = (agent: A) => definitionOf(agent, book)?.priority ?? 0;
  return pinnedFirst(agents.toSorted((a, b) => priority(b) - priority(a)));
};

function useRead(): Presets {
  const { presets } = useStores();
  return useSyncExternalStore(presets.watch, presets.current);
}

/** The presets, read again once `isWanted`, and what reads them again. */
export function usePresets(isWanted: boolean): { read: Presets; readAgain: () => void } {
  const { presets } = useStores();
  useEffect(() => {
    if (isWanted) presets.read();
  }, [presets, isWanted]);
  return { read: useRead(), readAgain: presets.read };
}

/**
 * Keeps the presets read, so that a changed preset file shows with no reload: as the daemon is reached,
 * and each time `onShown` calls the listener it is given.
 */
export function useFreshPresets(onShown: (listener: () => void) => () => void): Presets {
  const { client, presets } = useStores();
  useEffect(() => {
    if (client.isUp()) presets.read();
    const stops = [client.onUp(presets.read), onShown(presets.read)];
    return () => {
      for (const stop of stops) stop();
    };
  }, [client, presets, onShown]);
  return useRead();
}

/** The presets by key, the same map until they change. */
export function usePresetBook(): PresetBook {
  const read = useRead();
  return useMemo(
    () =>
      new Map((read.status === "ready" ? read.presets : []).map((preset) => [preset.key, preset])),
    [read],
  );
}
