import {
  SubtaskRow,
  TaskCard,
  TaskHolderRow,
  TaskNoteRow,
  TaskPageFields,
  TaskPastRow,
  type ViewBody,
} from "@bazhen/protocol/web";
import { useCallback, useMemo } from "react";
import type { Async } from "../store/async.ts";
import { useStores, useView } from "../store/hooks.ts";
import { viewRef } from "../store/views.ts";
import { fieldsReader, rowReader } from "./rows.ts";

export type { SubtaskRow, TaskCard, TaskHolderRow, TaskNoteRow, TaskPastRow };

/** One task and what hangs on it. A count is null when this build can't read it. */
export interface TaskInFull {
  /** Null when this build can't read it. */
  readonly card: TaskCard | null;
  /** The agents on it, as they were put on it, of `holderCount`. */
  readonly holders: readonly TaskHolderRow[];
  readonly holderCount: number | null;
  /** Those that were on it, the latest to leave first, of `pastCount`. */
  readonly past: readonly TaskPastRow[];
  readonly pastCount: number | null;
  /** The tasks made right under it, the oldest first, of `subtaskCount`. */
  readonly subtasks: readonly SubtaskRow[];
  readonly subtaskCount: number | null;
  /** Its notes, the newest first, of `noteCount`. */
  readonly notes: readonly TaskNoteRow[];
  readonly noteCount: number | null;
}

const VIEW = "work.task";
const cardReader = rowReader(VIEW, TaskCard);
const holderReader = rowReader(VIEW, TaskHolderRow);
const pastReader = rowReader(VIEW, TaskPastRow);
const subtaskReader = rowReader(VIEW, SubtaskRow);
const noteReader = rowReader(VIEW, TaskNoteRow);
const countReader = fieldsReader(VIEW, TaskPageFields);

/** One task, rendering again on each change; its rows keep their identity. */
export function useTask(id: string): Async<TaskInFull> {
  const stores = useStores();
  const select = useCallback(
    (body: ViewBody): TaskInFull => {
      const { task = [], holders = [], past = [], subtasks = [], notes = [] } = body.lists;
      const counts = countReader(stores)(body.fields);
      return {
        card: task.map(cardReader(stores))[0] ?? null,
        holders: holders.flatMap((raw) => holderReader(stores)(raw) ?? []),
        holderCount: counts?.holderCount ?? null,
        past: past.flatMap((raw) => pastReader(stores)(raw) ?? []),
        pastCount: counts?.pastCount ?? null,
        subtasks: subtasks.flatMap((raw) => subtaskReader(stores)(raw) ?? []),
        subtaskCount: counts?.subtaskCount ?? null,
        notes: notes.flatMap((raw) => noteReader(stores)(raw) ?? []),
        noteCount: counts?.noteCount ?? null,
      };
    },
    [stores],
  );
  return useView(
    useMemo(() => viewRef(VIEW, { id }), [id]),
    select,
  );
}
