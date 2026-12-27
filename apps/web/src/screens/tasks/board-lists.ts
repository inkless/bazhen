import { useMemo } from "react";
import { type Listed, type PagedLists, usePagedLists } from "../../subjects/paged.ts";
import { type ListedTask, listedId, tasksRead } from "../../subjects/task-list.ts";
import type { Tasks } from "../../subjects/tasks.ts";
import { timesOf } from "../list/when.ts";
import type { BoardChoices, BoardList } from "./choices.tsx";

/** How many of the tasks done last the board opens with. */
const DONE_LATELY = 5;

const EVERY_STATE = ["held", "available", "done", "putOff", "cancelled"] as const;

/** The list each task is in that the live view has: those open now, and those finished lately. */
function listsIn(live: Tasks | undefined): ReadonlyMap<string, BoardList> {
  if (live === undefined) return new Map();
  return new Map<string, BoardList>([
    ...live.held.map(({ id }) => [id, "held"] as const),
    ...live.available.map(({ id }) => [id, "available"] as const),
    ...live.putOff.map(({ id }) => [id, "putOff"] as const),
    ...live.finished.map(({ id, outcome }) => [id, outcome] as const),
  ]);
}

/**
 * The lists the board shows as it is narrowed, of the project named `project`, or of every one:
 * what goes on now and was done last, or each state's to its end. They are read again as `live`,
 * the view of what goes on now, changes; `isReady` false while what they are of isn't known.
 */
export function useBoardLists(
  { state, when, isAll, kept }: BoardChoices,
  project: string | undefined,
  live: Tasks | undefined,
  isReady: boolean,
): PagedLists<BoardList, ListedTask> {
  const isWhole = isAll || state !== "any" || when !== "any";
  const key = JSON.stringify([project ?? null, state, when, isWhole]);
  const lists = useMemo(() => {
    if (!isReady) return null;
    const listed = (list: BoardList, limit?: number): readonly [BoardList, Listed<ListedTask>] => [
      list,
      {
        isCut: limit !== undefined,
        read: tasksRead(() => ({
          ...timesOf(when, Date.now()),
          ...(list === "every" ? {} : { list }),
          ...(project === undefined ? {} : { project }),
          ...(limit === undefined ? {} : { limit }),
        })),
      },
    ];
    if (state !== "any") return new Map([listed(state)]);
    if (isWhole) return new Map(EVERY_STATE.map((list) => listed(list)));
    return new Map([
      listed("held"),
      listed("available"),
      listed("done", DONE_LATELY),
      // One task, for how many there are.
      listed("every", 1),
    ]);
  }, [project, state, when, isWhole, isReady]);
  const now = useMemo(() => listsIn(live), [live]);
  return usePagedLists(key, lists, listedId, now, kept);
}
