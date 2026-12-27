import {
  Search,
  type SearchFile,
  type SearchHit,
  type SearchPart,
  type SearchResult,
} from "@bazhen/protocol/web";
import {
  type Dispatch,
  type SetStateAction,
  useCallback,
  useEffect,
  useMemo,
  useState,
} from "react";
import { useStores } from "../store/hooks.ts";

export type { Search, SearchFile, SearchHit, SearchPart, SearchResult };

/** What a search or a list is narrowed to: each left out for all of it. */
export type Narrowed = {
  /** A project's name, null for what is in none. */
  readonly project?: string | null | undefined;
  /** Tasks alone, each by the time it was made, taken or finished, and not when a file was written. */
  readonly of?: "tasks" | undefined;
  readonly state?: TaskStands | undefined;
  readonly kind?: FileKind | undefined;
  /** What is from `since` on, and before `before`. */
  readonly since?: string | undefined;
  readonly before?: string | undefined;
};

/** What is searched for: every word of `find`. */
export type Sought = Narrowed & { readonly find: string };

export type FileKind = "web" | "text" | "picture";

export type TaskStands = NonNullable<SearchResult["task"]>["stands"];

/** What was found last: for what, when, and at which turn of the page that asked. */
export type HeldSearch = {
  readonly sought: Sought;
  readonly found: Search;
  readonly at: number;
  readonly turn: number;
  /** The folded parts the person opened. */
  readonly unfolded: readonly SearchPart[];
  /** Whether more than its first page was read, which a new search would lose. */
  readonly isReadOn: boolean;
};

/** What was found with one word left out. */
export type Fewer = { readonly word: string; readonly sought: Sought; readonly found: Search };

/** How long typing rests before it is searched for. */
const PAUSE_MS = 200;

/** How long what was found stands as it is for a page the person comes back to. */
const FRESH_MS = 60_000;

/** The most characters the daemon takes. */
const MOST_CHARS = 200;

/** The most words left out in turn where nothing has them all. */
const MOST_LEFT_OUT = 3;

export function searchPath({ find, project, ...narrowed }: Sought, after?: string): string {
  const query = new URLSearchParams({ find: find.trim().slice(0, MOST_CHARS) });
  if (project !== undefined) query.set("project", project ?? "");
  for (const [name, value] of Object.entries({ ...narrowed, after })) {
    if (value !== undefined) query.set(name, value);
  }
  return `/v1/search?${query.toString()}`;
}

/** What sets a result apart from every other. */
export const keyOf = ({ task, project, below }: SearchResult): string =>
  task?.id ?? JSON.stringify([project, below]);

/** `more`, the page after `last`, behind it; what moved between the two readings stands once. */
function joined(last: Search, more: Search): Search {
  const had = new Set(last.results.map(keyOf));
  const others = more.results.filter((result) => !had.has(keyOf(result)));
  return { ...more, results: [...last.results, ...others] };
}

/** How many were found, but for those that only have a file so named. */
export const countOf = ({ counts }: Search): number =>
  counts.number + counts.name + counts.heading + counts.text + counts.apart;

/** The words of `find`, each once. */
export const wordsOf = (find: string): readonly string[] => [
  ...new Map(
    find.split(/\s+/).flatMap((word) => (word ? [[word.toLowerCase(), word]] : [])),
  ).values(),
];

/** What is typed in a page's box, and what was found for it, for as long as the page is to keep them. */
export type SearchBox = {
  readonly query: string;
  readonly find: (query: string) => void;
  readonly searched: HeldSearch | null;
  readonly keepSearched: Dispatch<SetStateAction<HeldSearch | null>>;
};

export function useSearchBox(): SearchBox {
  const [query, setQuery] = useState("");
  const [searched, keepSearched] = useState<HeldSearch | null>(null);
  const find = useCallback((typed: string) => {
    setQuery(typed);
    if (typed.trim() === "") keepSearched(null);
  }, []);
  return useMemo(() => ({ query, find, searched, keepSearched }), [query, find, searched]);
}

export type Searching = {
  /** What was found last, which is for what was sought before while the next is searched for. */
  readonly held: HeldSearch | null;
  readonly isSearching: boolean;
  readonly failure: string | null;
  /** Searches for the same anew. */
  readonly again: () => void;
  /** Reads the page after; undefined at the end, and while one is read. */
  readonly readMore: (() => void) | undefined;
  /** Opens a folded part, for as long as the same words are sought. */
  readonly unfold: (part: SearchPart) => void;
};

/** `sought` as one object for as long as it asks for the same. */
function useSteady(sought: Sought | null): Sought | null {
  const { find, project, of, state, kind, since, before } = sought ?? {};
  return useMemo(
    () => (find === undefined ? null : { find, project, of, state, kind, since, before }),
    [find, project, of, state, kind, since, before],
  );
}

const messageOf = (error: unknown) => (error instanceof Error ? error.message : "it can't be read");

/**
 * Searches for what is `sought`, once it has stayed the same for a moment. A search no longer wanted
 * is given up, which ends it in the daemon too. `kept` holds what was found beyond the page's life.
 */
export function useSearch(
  sought: Sought | null,
  [held, keep]: readonly [HeldSearch | null, Dispatch<SetStateAction<HeldSearch | null>>],
): Searching {
  const { client } = useStores();
  const [turn, setTurn] = useState(() => {
    if (held === null) return 0;
    const isKept = held.isReadOn || Date.now() - held.at < FRESH_MS;
    return isKept ? held.turn : held.turn + 1;
  });
  const [failed, setFailed] = useState<{ asked: string; message: string } | null>(null);
  const [wanted, want] = useState<string | null>(null);
  const path = sought === null ? null : searchPath(sought);
  const asked = `${turn} ${path}`;
  const isDone = held !== null && asked === `${held.turn} ${searchPath(held.sought)}`;
  const failure = failed?.asked === asked ? failed.message : null;

  const latest = useSteady(sought);
  useEffect(() => {
    if (latest === null || isDone) return undefined;
    const reading = new AbortController();
    const { signal } = reading;
    const timer = setTimeout(() => {
      client.get(searchPath(latest), Search, { signal }).then(
        (found) => {
          if (signal.aborted) return;
          keep((last) => ({
            sought: latest,
            found,
            at: Date.now(),
            turn,
            unfolded: last?.sought.find === latest.find ? last.unfolded : [],
            isReadOn: false,
          }));
        },
        (error: unknown) => {
          if (!signal.aborted) setFailed({ asked, message: messageOf(error) });
        },
      );
    }, PAUSE_MS);
    return () => {
      clearTimeout(timer);
      reading.abort();
    };
  }, [client, latest, asked, turn, isDone, keep]);

  const next = isDone ? held.found.next : null;
  useEffect(() => {
    if (held === null || wanted === null || wanted !== next) return undefined;
    const reading = new AbortController();
    const { signal } = reading;
    client.get(searchPath(held.sought, wanted), Search, { signal }).then(
      (more) => {
        if (signal.aborted) return;
        keep((last) => last && { ...last, found: joined(last.found, more), isReadOn: true });
      },
      (error: unknown) => {
        if (signal.aborted) return;
        want(null);
        setFailed({ asked, message: messageOf(error) });
      },
    );
    return () => reading.abort();
  }, [client, held, wanted, next, asked, keep]);

  const readMore = useCallback(() => {
    setFailed(null);
    want(next);
  }, [next]);
  const isOther = held !== null && path !== searchPath(held.sought);
  return {
    held: failure !== null && isOther ? null : held,
    isSearching: path !== null && !isDone && failure === null,
    failure,
    again: useCallback(() => setTurn((last) => last + 1), []),
    readMore: next === null || next === wanted ? undefined : readMore,
    unfold: useCallback(
      (part) => keep((last) => last && { ...last, unfolded: [...last.unfolded, part] }),
      [keep],
    ),
  };
}

/** `sought` with each of its longest words left out in turn, as those are the likeliest to be amiss. */
export function withoutOne(sought: Sought): readonly { word: string; sought: Sought }[] {
  const words = wordsOf(sought.find);
  if (words.length < 2) return [];
  return words
    .toSorted((a, b) => b.length - a.length)
    .slice(0, MOST_LEFT_OUT)
    .map((word) => ({
      word,
      sought: { ...sought, find: words.filter((other) => other !== word).join(" ") },
    }));
}

/**
 * What is found with one word of `sought` left out, the fewest first: in its project, or where that
 * has nothing either, in all of them. Null while it is read, and where nothing is sought.
 */
export function useFewer(sought: Sought | null): readonly Fewer[] | null {
  const { client } = useStores();
  const path = sought === null ? null : searchPath(sought);
  const [read, setRead] = useState<{ path: string; fewer: readonly Fewer[] } | null>(null);
  const latest = useSteady(sought);
  useEffect(() => {
    if (latest === null) return undefined;
    const reading = new AbortController();
    const { signal } = reading;
    const find = async (from: Sought): Promise<readonly Fewer[]> => {
      const all = await Promise.all(
        withoutOne(from).map(async (one) => ({
          ...one,
          found: await client.get(searchPath(one.sought), Search, { signal }),
        })),
      );
      return all
        .filter(({ found }) => countOf(found) > 0)
        .toSorted((a, b) => countOf(a.found) - countOf(b.found));
    };
    const ask = async () => {
      const own = await find(latest);
      if (own.length > 0 || latest.project === undefined) return own;
      return find({ ...latest, project: undefined });
    };
    ask().then(
      (fewer) => {
        if (!signal.aborted) setRead({ path: searchPath(latest), fewer });
      },
      () => {
        if (!signal.aborted) setRead({ path: searchPath(latest), fewer: [] });
      },
    );
    return () => reading.abort();
  }, [client, latest]);
  return read !== null && read.path === path ? read.fewer : null;
}

/** Whether `sought` leaves out some states of tasks, some kinds of files or some time. */
export const isPicky = ({ state, kind, since, before }: Narrowed): boolean =>
  [state, kind, since, before].some((value) => value !== undefined);

/**
 * How many `sought` would find of any state, kind and time; null until it is known, and where it is
 * that already.
 */
export function useWider(sought: Sought | null): number | null {
  const { client } = useStores();
  const latest = useSteady(sought !== null && isPicky(sought) ? sought : null);
  const { find, project, of } = latest ?? {};
  const path = find === undefined ? null : searchPath({ find, project, of });
  const [read, setRead] = useState<{ path: string; count: number } | null>(null);
  useEffect(() => {
    if (path === null) return undefined;
    const reading = new AbortController();
    const { signal } = reading;
    client.get(path, Search, { signal }).then(
      (found) => {
        if (!signal.aborted) setRead({ path, count: countOf(found) });
      },
      // It is only an offer, so nothing is said where it can't be made.
      () => undefined,
    );
    return () => reading.abort();
  }, [client, path]);
  return read !== null && read.path === path ? read.count : null;
}
