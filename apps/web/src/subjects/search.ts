import {
  Search,
  type SearchFile,
  type SearchHit,
  type SearchName,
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

export type { Search, SearchFile, SearchHit, SearchName, SearchPart, SearchResult };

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
  /** Whether the person opened every name there is. */
  readonly isAllNames: boolean;
  /** Those called just so that the person opened, by the name of the row they stand under. */
  readonly called: ReadonlyMap<string, Called>;
  /** Whether more than its first page was read, which a new search would lose. */
  readonly isReadOn: boolean;
};

/** Names that are alike, as far as they were read. */
export type Called = { readonly names: readonly SearchName[]; readonly next: string | null };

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

/** Where a search is asked for, also one for names alone, from `after` on, or only the names that are `called` just so. */
export function searchPath(
  { find, project, ...narrowed }: Omit<Sought, "of"> & { readonly of?: string | undefined },
  after?: string,
  called?: string,
): string {
  const query = new URLSearchParams({ find: find.trim().slice(0, MOST_CHARS) });
  if (project !== undefined) query.set("project", project ?? "");
  for (const [name, value] of Object.entries({ ...narrowed, after, called })) {
    if (value !== undefined) query.set(name, value);
  }
  return `/v1/search?${query.toString()}`;
}

/** What sets a result apart from every other. */
export const keyOf = ({ task, project, below }: SearchResult): string =>
  task?.id ?? JSON.stringify([project, below]);

/** What sets a name apart from every other. */
export const nameKeyOf = ({ of, task, file, path }: SearchName): string =>
  of === "task" ? `task ${task?.id}` : `${of} ${file?.address ?? path}`;

/** Where a name is, from its project on: `larkspur › LK-214 › pictures`. */
export const placeOfName = ({ project, task, below }: SearchName): string =>
  [project ?? "No project", task && (task.shortId ?? task.title), ...below.split("/")]
    .filter(Boolean)
    .join(" › ");

/** `more` behind `last`; what moved between the two readings stands once. */
function joined<T>(last: readonly T[], more: readonly T[], keyed: (one: T) => string): T[] {
  const had = new Set(last.map(keyed));
  return [...last, ...more.filter((one) => !had.has(keyed(one)))];
}

/** Whether nothing has the words, so that the names found are only like them. */
export const isLike = ({ names }: Search): boolean => (names[0]?.like ?? null) !== null;

/** How many tasks and folders have the words in their text. */
export const textCountOf = ({ counts }: Search): number =>
  counts.heading + counts.text + counts.apart;

/** How many have the words, by their name or in their text. */
export const countOf = (found: Search): number =>
  (isLike(found) ? 0 : found.nameCount) + textCountOf(found);

/** A word, or several in quotes, which a phone curls; a quote that no other closes is a letter. */
const WORDS = /["“”„](?=\s*[^\s"“”„]).+?["“”„](?=\s|$)|\S+/gu;

/** The words of `find`, each once, those in quotes as one with its quotes. */
export const wordsOf = (find: string): readonly string[] => [
  ...new Map((find.match(WORDS) ?? []).map((word) => [word.toLowerCase(), word])).values(),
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
  /** Opens every name there is, then reads those after; undefined while one is read. */
  readonly moreNames: (() => void) | undefined;
  /** Reads more of those that are called just so; undefined while one is read. */
  readonly moreCalled: ((name: string) => void) | undefined;
};

/** What is read to stand behind what there is: results, names, or names that are called just so. */
type Wanted = { readonly asked: string } & (
  | { readonly of: "results" | "names"; readonly after: string }
  | { readonly of: "called"; readonly name: string; readonly after: string | undefined }
);

/** `held` with the page `more` of what was `wanted`. */
function withMore(held: HeldSearch, wanted: Wanted, more: Search): HeldSearch {
  const { found, called } = held;
  if (wanted.of === "called") {
    const names = joined(called.get(wanted.name)?.names ?? [], more.names, nameKeyOf);
    const opened: Called = { names, next: more.namesNext };
    return { ...held, called: new Map([...called, [wanted.name, opened]]) };
  }
  if (wanted.of === "names") {
    const names = joined(found.names, more.names, nameKeyOf);
    return { ...held, isReadOn: true, found: { ...found, names, namesNext: more.namesNext } };
  }
  const { names, nameCount, namesNext } = found;
  const results = joined(found.results, more.results, keyOf);
  return { ...held, isReadOn: true, found: { ...more, names, nameCount, namesNext, results } };
}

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
  const [wanted, want] = useState<Wanted | null>(null);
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
            isAllNames: last?.sought.find === latest.find && last.isAllNames,
            called: new Map(),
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

  // Another search in between has let go of it.
  const reads = isDone && wanted?.asked === asked ? wanted : null;
  useEffect(() => {
    if (latest === null || reads === null) return undefined;
    const reading = new AbortController();
    const { signal } = reading;
    const after = searchPath(latest, reads.after, reads.of === "called" ? reads.name : undefined);
    client.get(after, Search, { signal }).then(
      (more) => {
        if (signal.aborted) return;
        want(null);
        keep((last) => last && withMore(last, reads, more));
      },
      (error: unknown) => {
        if (signal.aborted) return;
        want(null);
        setFailed({ asked, message: messageOf(error) });
      },
    );
    return () => reading.abort();
  }, [client, latest, reads, asked, keep]);

  const { next = null, namesNext = null } = isDone ? held.found : {};
  const isAllNames = held?.isAllNames ?? false;
  const called = held?.called;
  const readMore = useCallback(() => {
    setFailed(null);
    if (next !== null) want({ asked, of: "results", after: next });
  }, [asked, next]);
  const moreNames = useCallback(() => {
    setFailed(null);
    if (!isAllNames) keep((last) => last && { ...last, isAllNames: true });
    else if (namesNext !== null) want({ asked, of: "names", after: namesNext });
  }, [asked, isAllNames, namesNext, keep]);
  const moreCalled = useCallback(
    (name: string) => {
      setFailed(null);
      want({ asked, of: "called", name, after: called?.get(name)?.next ?? undefined });
    },
    [asked, called],
  );
  const isOther = held !== null && path !== searchPath(held.sought);
  const isReady = isDone && reads === null;
  return {
    held: failure !== null && isOther ? null : held,
    isSearching: path !== null && !isDone && failure === null,
    failure,
    again: useCallback(() => setTurn((last) => last + 1), []),
    readMore: isReady && next !== null ? readMore : undefined,
    moreNames: isReady ? moreNames : undefined,
    moreCalled: isReady ? moreCalled : undefined,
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
