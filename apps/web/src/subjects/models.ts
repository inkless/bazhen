import { type HarnessId, type HarnessModel, HarnessModelsResponse } from "@bazhen/protocol/web";
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { useStores } from "../store/hooks.ts";

/** The models a harness offers, or why it can't be asked. */
export type OfferedModels =
  | { readonly status: "reading" }
  | { readonly status: "ready"; readonly models: readonly HarnessModel[] }
  | { readonly status: "failed"; readonly error: unknown };

/** The models of each harness asked for, kept for as long as what uses this is drawn. */
export interface ModelLists {
  /** What `harness` answered; still to come for one that hasn't been asked. */
  readonly of: (harness: HarnessId) => OfferedModels;
  /**
   * Asks `harness` for its models, unless it has answered or is being asked: the daemon runs or
   * calls the harness itself each time, which can take seconds. One that failed is asked again.
   */
  readonly ask: (harness: HarnessId) => void;
}

const READING: OfferedModels = { status: "reading" };

export function useModelLists(): ModelLists {
  const { client } = useStores();
  const [lists, setLists] = useState<Partial<Record<HarnessId, OfferedModels>>>({});
  const asked = useRef(new Set<HarnessId>());
  const reading = useRef<AbortController | null>(null);
  useEffect(
    () => () => {
      reading.current?.abort();
      reading.current = null;
      asked.current = new Set();
    },
    [],
  );
  const ask = useCallback(
    (harness: HarnessId) => {
      if (asked.current.has(harness)) return;
      asked.current.add(harness);
      reading.current ??= new AbortController();
      const { signal } = reading.current;
      const land = (found: OfferedModels) => {
        if (!signal.aborted) setLists((now) => ({ ...now, [harness]: found }));
      };
      land(READING);
      client.get(`/v1/harnesses/${harness}/models`, HarnessModelsResponse, signal).then(
        ({ models }) => land({ status: "ready", models }),
        (error: unknown) => {
          if (!signal.aborted) asked.current.delete(harness);
          land({ status: "failed", error });
        },
      );
    },
    [client],
  );
  return useMemo(() => ({ of: (harness) => lists[harness] ?? READING, ask }), [lists, ask]);
}
