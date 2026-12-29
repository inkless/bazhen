import { Spending } from "@bazhen/protocol/web";
import { useCallback, useEffect, useRef, useState } from "react";
import { useStores } from "../store/hooks.ts";

export type {
  Spending,
  SpendingAgent,
  SpendingAmount,
  SpendingDay,
  SpendingProject,
} from "@bazhen/protocol/web";

/** How many days back the daemon counts, today with them. */
export type SpendingDays = 1 | 7 | 30;

export interface SpendingAsked {
  readonly days: SpendingDays;
  /** The project whose agents alone count, empty for those in none; null for every agent. */
  readonly project: string | null;
  /** The most agents to list. */
  readonly limit: number;
}

export interface ReadSpending {
  /** Null until it is first read. Kept while what is asked next is read, and when a later read of the same fails. */
  readonly spending: Spending | null;
  /** Why the last read failed. */
  readonly failed: { readonly why: string } | null;
}

/** What was read, and of which days and project. */
type Kept = ReadSpending & { readonly of: string };

const NOT_READ: Kept = { spending: null, failed: null, of: "" };

function pathOf({ days, project, limit }: SpendingAsked): string {
  const query = new URLSearchParams({ days: String(days), limit: String(limit) });
  if (project !== null) query.set("project", project);
  return `/v1/spending?${query.toString()}`;
}

/**
 * What agents spent, read at once and as other days or another project are asked for, and again as the
 * page comes in sight and as the daemon is reached again: nothing tells of a change.
 */
export function useSpending({ days, project, limit }: SpendingAsked): ReadSpending & {
  readonly readAgain: () => void;
} {
  const { client } = useStores();
  const [{ spending, failed }, setRead] = useState(NOT_READ);
  const path = pathOf({ days, project, limit });
  const of = pathOf({ days, project, limit: 0 });
  const again = useRef<() => void>(() => undefined);
  useEffect(() => {
    let reading = new AbortController();
    const ask = async () => {
      reading.abort();
      reading = new AbortController();
      const { signal } = reading;
      try {
        const read = await client.get(path, Spending, { signal });
        if (!signal.aborted) setRead({ spending: read, failed: null, of });
      } catch (error) {
        if (signal.aborted) return;
        const why = error instanceof Error ? error.message : String(error);
        setRead((last) => ({
          spending: last.of === of ? last.spending : null,
          failed: { why },
          of,
        }));
      }
    };
    const askNow = () => void ask();
    const askInSight = () => {
      if (document.visibilityState === "visible") askNow();
    };
    again.current = askNow;
    askNow();
    document.addEventListener("visibilitychange", askInSight);
    const stop = client.onUp(askNow);
    return () => {
      document.removeEventListener("visibilitychange", askInSight);
      stop();
      reading.abort();
    };
  }, [client, path, of]);
  const readAgain = useCallback(() => again.current(), []);
  return { spending, failed, readAgain };
}
