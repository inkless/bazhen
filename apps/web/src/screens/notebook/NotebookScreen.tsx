import { ErrorState } from "@bazhen/web-ui/ErrorState.tsx";
import { Skeleton } from "@bazhen/web-ui/Skeleton.tsx";
import { useProjects } from "../../shell/project.tsx";
import { useFleet } from "../../subjects/fleet.ts";
import { countOf, type Sought, useFewer, useSearch } from "../../subjects/search.ts";
import { useNotebook } from "../../subjects/task-files.ts";
import { useClock } from "../live.ts";
import { SearchResults } from "../search/SearchResults.tsx";
import { useNotebookChoices } from "./choices.tsx";
import type { Picked } from "./folders.ts";
import { NotebookPage } from "./NotebookPage.tsx";

/** How often the files' ages move on. */
const TICK_MS = 30_000;

/** The project `picked`, as a search takes it. */
const nameOf = (picked: Picked) =>
  typeof picked === "object" ? picked.project : picked === "none" ? null : undefined;

/**
 * The notebook's first page, live. It opens in the project the rest of the app is in, so it waits for
 * the projects too. `now` pins the clock its ages are counted to.
 */
export function NotebookScreen({ now }: { now?: number }) {
  const { read } = useNotebook();
  const clock = useClock(TICK_MS, now);
  const fleet = useFleet();
  const { projects, current, isRead } = useProjects();
  const choices = useNotebookChoices();
  const isWaiting = fleet.status === "loading" || (fleet.data !== undefined && !isRead);
  const startsIn: Picked =
    !isRead || current === undefined ? "all" : current.isNone ? "none" : { project: current.name };
  const known = projects.map(({ name, isNone }) => (isNone ? null : name));
  const { query, searched, keepSearched, find, pick } = choices;
  const picked = choices.picked ?? startsIn;
  const isSought = query.trim() !== "" && !isWaiting;
  const sought: Sought | null = isSought ? { find: query, project: nameOf(picked) } : null;
  const searching = useSearch(sought, [searched, keepSearched]);
  const { held } = searching;
  const isNone = held !== null && !held.found.outOfTime && countOf(held.found) === 0;
  const fewer = useFewer(isSought && isNone ? held.sought : null);
  const results = isSought && (
    <SearchResults
      searching={searching}
      fewer={fewer}
      now={clock}
      onSeek={(next) => {
        if (next.find !== undefined) find(next.find);
        if (next.isEverywhere === true) pick("all");
      }}
    />
  );
  const page = {
    query,
    find,
    pick,
    picked,
    known,
    isWaiting,
    now: clock,
    results: results || undefined,
  };
  if (read.status === "reading" || isWaiting) {
    return (
      <NotebookPage {...page}>
        <Skeleton label="Loading the notebook" />
      </NotebookPage>
    );
  }
  return (
    <NotebookPage {...page} notebook={read.data}>
      {read.status === "failed" && (
        <ErrorState message={`Couldn't list the notebook: ${read.message}`} />
      )}
    </NotebookPage>
  );
}
