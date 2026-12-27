import { Search, type SearchResult } from "@bazhen/protocol/web";
import type { ReadPage } from "./paged.ts";
import { keyOf, type Narrowed, searchPath } from "./search.ts";

/** A task or a folder with what was written in it last. */
export interface Written {
  readonly result: SearchResult;
  /** Whether others may be missing beside it, which the daemon didn't list. */
  readonly isCut: boolean;
}

export const writtenId = ({ result }: Written): string => keyOf(result);

/**
 * Reads what was written of what `narrowed` leaves, the last first, and tells `onProjects` of every
 * project an answer names, null for none.
 */
export const readWritten =
  (
    narrowed: Narrowed,
    onProjects: (names: readonly (string | null)[]) => void,
  ): ReadPage<Written> =>
  async (client, after, signal) => {
    const path = searchPath({ ...narrowed, find: "" }, after ?? undefined);
    const found = await client.get(path, Search, { signal });
    const { results, counts, elsewhere, next, more, outOfTime } = found;
    onProjects([...results, ...elsewhere].map(({ project }) => project));
    if (outOfTime && results.length === 0) throw new Error("Bazhen ran out of time listing it");
    return {
      rows: results.map((result) => ({ result, isCut: more || outOfTime })),
      count: Object.values(counts).reduce((sum, n) => sum + n, 0),
      next,
    };
  };
