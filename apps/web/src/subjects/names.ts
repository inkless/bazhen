import { Search } from "@bazhen/protocol/web";
import { useCallback, useEffect, useState } from "react";
import { useStores } from "../store/hooks.ts";
import { type SearchName, searchPath } from "./search.ts";

/** What is asked for by its name: everything, tasks alone, or files and folders alone. */
export type NamesSought = {
  readonly find: string;
  readonly of: "names" | "taskNames" | "fileNames";
};

/** What was found last by its name, and by which search; none where that failed. */
export type NamesFound = {
  readonly path: string;
  readonly names: readonly SearchName[];
  readonly hasFailed: boolean;
};

/** How long typing rests before names are asked for. No file is read for them, so it is short. */
const PAUSE_MS = 100;

/**
 * What the daemon knows by its name, in every project, and what asks for it. What was found stays until
 * the next is, and goes once nothing is asked for. A search no longer wanted is given up, also where
 * `isWanted` ends.
 */
export function useNames(
  isWanted: boolean,
): readonly [NamesFound | null, (sought: NamesSought | null) => void] {
  const { client } = useStores();
  const [path, setPath] = useState<string | null>(null);
  const [found, setFound] = useState<NamesFound | null>(null);
  const ask = useCallback((sought: NamesSought | null) => {
    setPath(sought && searchPath(sought));
    if (sought === null) setFound(null);
  }, []);
  useEffect(() => {
    if (path === null || !isWanted) return undefined;
    const reading = new AbortController();
    const { signal } = reading;
    const tell = (names: readonly SearchName[], hasFailed: boolean) => {
      if (!signal.aborted) setFound({ path, names, hasFailed });
    };
    const timer = setTimeout(() => {
      client.get(path, Search, { signal }).then(
        ({ names }) => tell(names, false),
        () => tell([], true),
      );
    }, PAUSE_MS);
    return () => {
      clearTimeout(timer);
      reading.abort();
    };
  }, [client, path, isWanted]);
  return [found, ask];
}
