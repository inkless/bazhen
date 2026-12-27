import { ErrorState } from "@bazhen/web-ui/ErrorState.tsx";
import { Skeleton } from "@bazhen/web-ui/Skeleton.tsx";
import { useCallback, useEffect, useMemo } from "react";
import { useProjects } from "../../shell/project.tsx";
import { useFleet } from "../../subjects/fleet.ts";
import { usePagedLists } from "../../subjects/paged.ts";
import {
  countOf,
  type Narrowed,
  type Sought,
  useFewer,
  useSearch,
  useWider,
} from "../../subjects/search.ts";
import { readWritten, writtenId } from "../../subjects/written.ts";
import { timesOf } from "../list/when.ts";
import { useClock } from "../live.ts";
import { SearchResults } from "../search/SearchResults.tsx";
import { useNotebookChoices } from "./choices.tsx";
import type { Picked } from "./folders.ts";
import { NotebookPage } from "./NotebookPage.tsx";

/** How often the files' ages move on. */
const TICK_MS = 30_000;

const NONE_CHANGED: ReadonlyMap<string, "written"> = new Map();

/** The project `picked`, as a search takes it. */
const nameOf = (picked: Picked) =>
  typeof picked === "object" ? picked.project : picked === "none" ? null : undefined;

/**
 * The notebook's first page, live. It opens in the project the rest of the app is in, so it waits for
 * the projects too. `now` pins the clock its ages are counted to.
 */
export function NotebookScreen({ now }: { now?: number }) {
  const clock = useClock(TICK_MS, now);
  const fleet = useFleet();
  const { projects, current, isRead } = useProjects();
  const choices = useNotebookChoices();
  const isWaiting = fleet.status === "loading" || (fleet.data !== undefined && !isRead);
  const startsIn: Picked =
    !isRead || current === undefined ? "all" : current.isNone ? "none" : { project: current.name };
  const known = projects.map(({ name, isNone }) => (isNone ? null : name));
  const { query, searched, keepSearched, find, pick, narrow, see } = choices;
  const picked = choices.picked ?? startsIn;
  const isSought = query.trim() !== "" && !isWaiting;
  const today = new Date(clock).setHours(0, 0, 0, 0);
  const project = nameOf(picked);
  const narrowed = useMemo(
    (): Narrowed => ({
      project,
      kind: choices.kind === "any" ? undefined : choices.kind,
      ...timesOf(choices.when, today),
    }),
    [project, choices.kind, choices.when, today],
  );
  const lists = useMemo(
    () =>
      isWaiting ? null : new Map([["written", { read: readWritten(narrowed, see) }] as const]),
    [isWaiting, narrowed, see],
  );
  const written = usePagedLists(
    JSON.stringify([narrowed]),
    lists,
    writtenId,
    NONE_CHANGED,
    choices.kept,
  );
  const { readMore, readAgain } = written;
  useEffect(() => {
    const onReturn = () => {
      if (document.visibilityState === "visible") readAgain();
    };
    document.addEventListener("visibilitychange", onReturn);
    return () => document.removeEventListener("visibilitychange", onReturn);
  }, [readAgain]);
  const onMore = useCallback(() => readMore("written"), [readMore]);
  const sought: Sought | null = isSought ? { find: query, ...narrowed } : null;
  const searching = useSearch(sought, [searched, keepSearched]);
  const { held } = searching;
  const isNone = held !== null && !held.found.outOfTime && countOf(held.found) === 0;
  const none = isSought && isNone ? held.sought : null;
  const fewer = useFewer(none);
  const wider = useWider(none);
  const results = isSought && (
    <SearchResults
      searching={searching}
      fewer={fewer}
      wider={wider}
      now={clock}
      onSeek={(next) => {
        if (next.find !== undefined) find(next.find);
        if (next.isEverywhere === true) pick("all");
        if (next.isOfAny === true) narrow({ kind: "any", when: "any" });
      }}
    />
  );
  const list = isWaiting ? undefined : written.read?.lists.get("written");
  return (
    <NotebookPage
      choices={choices}
      picked={picked}
      list={list}
      onMore={onMore}
      known={known}
      now={clock}
      isWaiting={isWaiting}
      results={results || undefined}
    >
      {list === undefined && written.failed === null && <Skeleton label="Loading the notebook" />}
      {written.failed !== null && (
        <ErrorState message={`Couldn't list the notebook: ${written.failed}`} onRetry={readAgain} />
      )}
    </NotebookPage>
  );
}
