import { ErrorState } from "@bazhen/web-ui/ErrorState.tsx";
import { Skeleton } from "@bazhen/web-ui/Skeleton.tsx";
import { use, useCallback, useEffect, useMemo } from "react";
import { DestinationContext, soughtBy } from "../../shell/addresses.ts";
import { useProjects } from "../../shell/project.tsx";
import type { SizeClass } from "../../shell/Shell.tsx";
import { useFleet } from "../../subjects/fleet.ts";
import { useOpenedLast } from "../../subjects/notebook-opened.ts";
import { useNotebookView } from "../../subjects/notebook-view.ts";
import { usePagedLists } from "../../subjects/paged.ts";
import type { Narrowed } from "../../subjects/search.ts";
import { readWritten, writtenId } from "../../subjects/written.ts";
import { timesOf } from "../list/when.ts";
import { useClock } from "../live.ts";
import { Found } from "../search/Found.tsx";
import { useNotebookChoices } from "./choices.tsx";
import { idOf, type Picked } from "./folders.ts";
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
export function NotebookScreen({ size, now }: { size: SizeClass; now?: number }) {
  const clock = useClock(TICK_MS, now);
  const fleet = useFleet();
  const { projects, current, isRead } = useProjects();
  const choices = useNotebookChoices();
  const destinationOf = use(DestinationContext);
  const isWaiting = fleet.status === "loading" || (fleet.data !== undefined && !isRead);
  const startsIn: Picked =
    !isRead || current === undefined ? "all" : current.isNone ? "none" : { project: current.name };
  const known = projects.map(({ name, isNone }) => (isNone ? null : name));
  const { query, pick, narrow, see } = choices;
  const picked = choices.picked ?? startsIn;
  const view = useNotebookView();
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
  const { shows } = view.of(idOf(picked));
  const isNarrowed = choices.kind !== "any" || choices.when !== "any";
  const isLately = !isNarrowed && !isSought && (shows === "folders" || !choices.isAll);
  const opened = useOpenedLast(project, isLately && !isWaiting);
  // What comes over the rows later would push them down, under a pointer.
  const isOpenedDue = isLately && shows === "latest" && opened.files === undefined;
  const onMore = useCallback(() => readMore("written"), [readMore]);
  const results = isSought && (
    <Found
      sought={{ find: soughtBy(query, destinationOf), ...narrowed }}
      box={choices}
      now={clock}
      onEverywhere={() => pick("all")}
      onAny={() => narrow({ kind: "any", when: "any" })}
    />
  );
  const list = isWaiting || isOpenedDue ? undefined : written.read?.lists.get("written");
  return (
    <NotebookPage
      choices={choices}
      picked={picked}
      size={size}
      shows={shows}
      onShow={(to) => view.show(idOf(picked), to)}
      list={list}
      onMore={onMore}
      known={known}
      now={clock}
      isWaiting={isWaiting}
      results={results || undefined}
      opened={opened}
    >
      {list === undefined && written.failed === null && <Skeleton label="Loading the notebook" />}
      {written.failed !== null && (
        <ErrorState message={`Couldn't list the notebook: ${written.failed}`} onRetry={readAgain} />
      )}
    </NotebookPage>
  );
}
