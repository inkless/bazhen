import { type RefObject, useCallback, useEffect, useLayoutEffect, useRef } from "react";
import { SETTLE_MS } from "../../shell/keys/wait.ts";
import { type NamedTask, taskName } from "../../subjects/tasks.ts";
import type { DrawnRow } from "./drawn-rows.ts";

/** Finds what scrolls the rows, given what holds them. */
export type PaneOf = (place: HTMLElement) => HTMLElement | null;

/**
 * A row as drawn: which it is, whether it says it has ended, and the title of its agent's task,
 * either of which may take it more lines.
 */
interface Drawn {
  readonly id: string;
  readonly ended: boolean;
  readonly task: string | undefined;
}

/** The rows of `now` that may be where another was: all from the first place it differs. */
function movedRows(before: readonly Drawn[], now: readonly Drawn[]) {
  const first = now.findIndex(({ id, ended, task }, at) => {
    const was = before[at];
    return was?.id !== id || was.ended !== ended || was.task !== task;
  });
  return first < 0 ? [] : now.slice(first);
}

/**
 * A click could land on a row that has just come up or moved under the pointer, as the list or a task's
 * title changed, or its pane scrolled with it. What this gives says whether a click or tap on row `id`
 * comes within `SETTLE_MS` of that, or of the last one it said so of. The keys have a wait of their own
 * (`wait.ts`), which begins as focus comes to a row; the two restart apart.
 *
 * `rows` is undefined until the list has loaded; `tasks` has the task each row says its agent holds, by
 * the agent's id. `place` is on what holds the rows. The first draw is compared with `before`: none of
 * its rows has moved where that isn't given, and with no rows in it all have just come.
 */
export function useMovedRows(
  rows: readonly DrawnRow[] | undefined,
  tasks: ReadonlyMap<string, NamedTask>,
  place: RefObject<HTMLElement | null>,
  paneOf: PaneOf,
  before?: readonly [],
): (id: string) => boolean {
  const drawn = useRef<readonly Drawn[] | undefined>(before);
  const shifted = useRef<ReadonlySet<string>>(new Set());
  const movedAt = useRef(-Infinity);
  // Where the pane was last seen scrolled to, so a draw that scrolls it is known.
  const scrolled = useRef(0);

  const paneNow = useCallback(
    () => (place.current === null ? null : paneOf(place.current)),
    [place, paneOf],
  );

  useEffect(() => {
    // Heard on its way down, as a pane's scroll doesn't come up, and the pane may hold the rows' place.
    const onScroll = ({ target }: Event) => {
      const pane = paneNow();
      if (pane !== null && target === pane) scrolled.current = pane.scrollTop;
    };
    document.addEventListener("scroll", onScroll, true);
    return () => document.removeEventListener("scroll", onScroll, true);
  }, [paneNow]);

  useLayoutEffect(() => {
    if (rows === undefined) return;
    const last = drawn.current;
    const now = rows.map(({ row: { id, agentId }, ended }) => {
      const task = agentId === null ? undefined : tasks.get(agentId);
      return { id, ended, task: task && taskName(task) };
    });
    drawn.current = now;
    if (last === undefined) return;
    const top = paneNow()?.scrollTop ?? 0;
    const differ = movedRows(last, now);
    const changed = last.length !== now.length || differ.length > 0;
    const rowsMoved = changed && top !== scrolled.current ? now : differ;
    scrolled.current = top;
    if (rowsMoved.length === 0) return;
    const at = performance.now();
    const waiting = at - movedAt.current < SETTLE_MS;
    shifted.current = new Set([
      ...(waiting ? shifted.current : []),
      ...rowsMoved.map(({ id }) => id),
    ]);
    movedAt.current = at;
  }, [rows, tasks, paneNow]);

  return useCallback((id: string) => {
    const at = performance.now();
    if (!shifted.current.has(id) || at - movedAt.current >= SETTLE_MS) return false;
    movedAt.current = at;
    return true;
  }, []);
}
