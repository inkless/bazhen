import { useCallback, useEffect, useRef, useState } from "react";
import { useStores } from "../store/hooks.ts";

type Client = ReturnType<typeof useStores>["client"];

/** A page of a list, as the daemon gives it: `next` asks for the one after, null at the end. */
export interface Page<T> {
  readonly rows: readonly T[];
  /** How many the list has, on this page or not. */
  readonly count: number;
  readonly next: string | null;
}

/** The pages read of a list, as one. */
export interface Paged<T> extends Page<T> {
  /** The page after them: being read, or why it couldn't be. */
  readonly more: "idle" | "reading" | { readonly why: string };
}

/** Reads a list's page after `after`, or its first. */
export type ReadPage<T> = (
  client: Client,
  after: string | null,
  signal: AbortSignal,
) => Promise<Page<T>>;

/** One of the lists a screen shows. */
export interface Listed<T> {
  readonly read: ReadPage<T>;
  /** Only its first page is shown. */
  readonly isCut?: boolean;
}

/** The lists read for `key`, by their names. */
export interface ReadLists<K, T> {
  readonly key: string;
  readonly lists: ReadonlyMap<K, Paged<T>>;
}

/**
 * `old` with its first page read again as `first`: what that brought comes first, once, and what
 * was read before stays under it, but for the rows that have gone from the list. Where `first` has
 * none of them, others may lie between, so the list begins anew.
 */
export function renewed<T>(
  old: Paged<T>,
  first: Page<T>,
  idOf: (row: T) => string,
  hasGone: (row: T) => boolean,
): Paged<T> {
  const ids = new Set(first.rows.map(idOf));
  const isApart = !old.rows.some((row) => ids.has(idOf(row)));
  const under =
    first.next === null || isApart
      ? []
      : old.rows.filter((row) => !ids.has(idOf(row)) && !hasGone(row));
  if (under.length === 0) return { ...first, more: "idle" };
  return { ...old, rows: [...first.rows, ...under], count: first.count };
}

/** `old` with the page after it, without the rows it has, as one may have moved down since. */
export function continued<T>(old: Paged<T>, page: Page<T>, idOf: (row: T) => string): Paged<T> {
  const ids = new Set(old.rows.map(idOf));
  return {
    ...page,
    rows: [...old.rows, ...page.rows.filter((row) => !ids.has(idOf(row)))],
    more: "idle",
  };
}

/** `read` with no page being read, as it was left. */
const atRest = <K, T>({ key, lists }: ReadLists<K, T>): ReadLists<K, T> => ({
  key,
  lists: new Map(
    [...lists].map(([name, list]) => [
      name,
      list.more === "reading" ? { ...list, more: "idle" } : list,
    ]),
  ),
});

const NOT_YET = { again: () => undefined, more: () => undefined };

const whyOf = (error: unknown) => (error instanceof Error ? error.message : String(error));

export interface PagedLists<K, T> {
  /**
   * What was read last, of another key while this one's is being read; null until any is, and once
   * this one's couldn't be.
   */
  readonly read: ReadLists<K, T> | null;
  /** Why the first pages couldn't be read; null when they could. */
  readonly failed: string | null;
  /** Reads the page after the last of one list. */
  readonly readMore: (list: K) => void;
  readonly readAgain: () => void;
}

/**
 * The first pages of `lists`, which land together, and the pages after them as they are asked for.
 * The first are read again as the daemon is reached again and as `changed` is another, which says
 * by a row's id the list it is known to be in now. `key` names what is asked, `lists` must be the
 * same while it is, or null while they can't be read yet, and `kept` is what an earlier screen
 * read, shown at once if it is of `key`.
 */
export function usePagedLists<K, T>(
  key: string,
  lists: ReadonlyMap<K, Listed<T>> | null,
  idOf: (row: T) => string,
  changed: ReadonlyMap<string, K>,
  kept: { current: ReadLists<K, T> | null },
): PagedLists<K, T> {
  const { client } = useStores();
  const [read, setRead] = useState(() => (kept.current?.key === key ? atRest(kept.current) : null));
  const [failure, setFailure] = useState<{ key: string; why: string } | null>(null);
  const known = useRef(changed);
  const acts = useRef<{ again: () => void; more: (list: K) => void }>(NOT_YET);

  // Before the one that reads, so that the first read is one.
  useEffect(() => {
    if (known.current === changed) return;
    known.current = changed;
    acts.current.again();
  }, [changed]);

  useEffect(() => {
    if (lists === null) return undefined;
    const over = new AbortController();
    const { signal } = over;
    let isReading = false;
    let isAskedAgain = false;
    const change = (list: K, to: (old: Paged<T>) => Paged<T>) =>
      setRead((last) => {
        const old = last?.lists.get(list);
        if (last === null || last.key !== key || old === undefined) return last;
        return { key, lists: new Map(last.lists).set(list, to(old)) };
      });
    const first = async () => {
      const pages = [...lists].map(
        async ([list, { read: of }]) => [list, await of(client, null, signal)] as const,
      );
      const landed = await Promise.all(pages);
      if (signal.aborted) return;
      setFailure(null);
      setRead((last) => ({
        key,
        lists: new Map(
          landed.map(([list, page]) => {
            const old = last?.key === key ? last.lists.get(list) : undefined;
            if (old === undefined || lists.get(list)?.isCut)
              return [list, { ...page, more: "idle" }];
            const hasGone = (row: T) => (known.current.get(idOf(row)) ?? list) !== list;
            return [list, renewed(old, page, idOf, hasGone)];
          }),
        ),
      }));
    };
    const again = async () => {
      isAskedAgain = true;
      if (isReading) return;
      isReading = true;
      while (isAskedAgain && !signal.aborted) {
        isAskedAgain = false;
        try {
          await first();
        } catch (error) {
          if (!signal.aborted) setFailure({ key, why: whyOf(error) });
        }
      }
      isReading = false;
    };
    const beingRead = new Set<K>();
    const more = async (list: K, after: string) => {
      if (beingRead.has(list)) return;
      beingRead.add(list);
      change(list, (old) => ({ ...old, more: "reading" }));
      try {
        const page = await lists.get(list)?.read(client, after, signal);
        // A list begun anew meanwhile goes on from elsewhere.
        if (page !== undefined)
          change(list, (old) => (old.next === after ? continued(old, page, idOf) : old));
      } catch (error) {
        if (!signal.aborted) change(list, (old) => ({ ...old, more: { why: whyOf(error) } }));
      }
      beingRead.delete(list);
    };
    acts.current = {
      again: () => void again(),
      more: (list) => {
        const after = kept.current?.key === key ? kept.current.lists.get(list)?.next : null;
        if (typeof after === "string") void more(list, after);
      },
    };
    void again();
    const stop = client.onUp(() => void again());
    return () => {
      acts.current = NOT_YET;
      stop();
      over.abort();
    };
  }, [client, key, lists, idOf, kept]);

  useEffect(() => {
    if (read !== null) kept.current = read;
  }, [read, kept]);

  const readMore = useCallback((list: K) => acts.current.more(list), []);
  const readAgain = useCallback(() => acts.current.again(), []);
  const failed = failure?.key === key ? failure.why : null;
  return {
    read: failed !== null && read?.key !== key ? null : read,
    failed,
    readMore,
    readAgain,
  };
}
