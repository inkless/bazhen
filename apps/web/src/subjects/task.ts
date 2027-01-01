import {
  OpenBelowRow,
  type ReopenTaskRequest,
  ReopenTaskResponse,
  SubtaskRow,
  TaskCard,
  TaskCommandResponse,
  TaskHolderRow,
  TaskLinkRow,
  TaskNoteRow,
  TaskPageFields,
  TaskPastRow,
  TaskWait,
  type ViewBody,
} from "@bazhen/protocol/web";
import { useCallback, useMemo } from "react";
import type { Async } from "../store/async.ts";
import { useKeptView, useStores, useView } from "../store/hooks.ts";
import { viewRef } from "../store/views.ts";
import { fieldsReader, rowReader } from "./rows.ts";

export type {
  OpenBelowRow,
  SubtaskRow,
  TaskCard,
  TaskHolderRow,
  TaskLinkRow,
  TaskNoteRow,
  TaskPastRow,
  TaskWait,
};

/** One task and what hangs on it. A count is null when this build can't read it. */
export interface TaskInFull {
  /** Null when this build can't read it. */
  readonly card: TaskCard | null;
  /** Its links, the last added or changed first, of `linkCount`. */
  readonly links: readonly TaskLinkRow[];
  readonly linkCount: number | null;
  /** The agents on it, as they were put on it, of `holderCount`. */
  readonly holders: readonly TaskHolderRow[];
  readonly holderCount: number | null;
  /** Those that were on it, the latest to leave first, of `pastCount`. */
  readonly past: readonly TaskPastRow[];
  readonly pastCount: number | null;
  /** The tasks made right under it, the open ones first, of `subtaskCount`. */
  readonly subtasks: readonly SubtaskRow[];
  readonly subtaskCount: number | null;
  /** How many of them all are done, and not cancelled. */
  readonly subtaskDoneCount: number | null;
  /** The open tasks under it at any depth, of `openBelowCount`. */
  readonly openBelow: readonly OpenBelowRow[];
  readonly openBelowCount: number | null;
  /** Its notes, the newest first, of `noteCount`. */
  readonly notes: readonly TaskNoteRow[];
  readonly noteCount: number | null;
  /** The first of the open tasks it waits for, in the order said, of `waitsOnCount`. */
  readonly waitsOn: readonly TaskWait[];
  readonly waitsOnCount: number | null;
}

const VIEW = "work.task";
const cardReader = rowReader(VIEW, TaskCard);
const linkReader = rowReader(VIEW, TaskLinkRow);
const holderReader = rowReader(VIEW, TaskHolderRow);
const pastReader = rowReader(VIEW, TaskPastRow);
const subtaskReader = rowReader(VIEW, SubtaskRow);
const openBelowReader = rowReader(VIEW, OpenBelowRow);
const noteReader = rowReader(VIEW, TaskNoteRow);
const waitReader = rowReader(VIEW, TaskWait);
const countReader = fieldsReader(VIEW, TaskPageFields);

/** One task, rendering again on each change; its rows keep their identity. */
export function useTask(id: string): Async<TaskInFull> {
  const stores = useStores();
  const select = useCallback(
    (body: ViewBody): TaskInFull => {
      const {
        task = [],
        links = [],
        holders = [],
        past = [],
        subtasks = [],
        notes = [],
        openBelow = [],
        waitsOn = [],
      } = body.lists;
      const counts = countReader(stores)(body.fields);
      return {
        card: task.map(cardReader(stores))[0] ?? null,
        links: links.flatMap((raw) => linkReader(stores)(raw) ?? []),
        linkCount: counts?.linkCount ?? null,
        holders: holders.flatMap((raw) => holderReader(stores)(raw) ?? []),
        holderCount: counts?.holderCount ?? null,
        past: past.flatMap((raw) => pastReader(stores)(raw) ?? []),
        pastCount: counts?.pastCount ?? null,
        subtasks: subtasks.flatMap((raw) => subtaskReader(stores)(raw) ?? []),
        subtaskCount: counts?.subtaskCount ?? null,
        subtaskDoneCount: counts?.subtaskDoneCount ?? null,
        openBelow: openBelow.flatMap((raw) => openBelowReader(stores)(raw) ?? []),
        openBelowCount: counts?.openBelowCount ?? null,
        notes: notes.flatMap((raw) => noteReader(stores)(raw) ?? []),
        noteCount: counts?.noteCount ?? null,
        waitsOn: waitsOn.flatMap((raw) => waitReader(stores)(raw) ?? []),
        waitsOnCount: counts?.waitsOnCount ?? null,
      };
    },
    [stores],
  );
  const ref = useMemo(() => viewRef(VIEW, { id }), [id]);
  useKeptView(ref);
  return useView(ref, select);
}

/** What should change in a task opened again, if anything is said of it. */
export type ReopenAsked = Pick<ReopenTaskRequest, "note">;

/**
 * What the person can do to a task. Each posts once under the key given, which a try again gives
 * again so it can't happen twice, and rejects with a ProblemError; the view says what came of it.
 */
export interface TaskActions {
  newKey(): string;
  /** Ends it. `cascade` cancels the open tasks under it too, which else stay open. */
  cancel(id: string, cascade: boolean, key: string): Promise<void>;
  /** Opens an ended one again: the daemon gives it back to the agent last on it, if it can take it. */
  reopen(id: string, asked: ReopenAsked, key: string): Promise<void>;
}

export function useTaskActions(): TaskActions {
  const { client } = useStores();
  return useMemo(() => {
    const pathOf = (id: string, verb: string) => `/v1/tasks/${encodeURIComponent(id)}/${verb}`;
    return {
      newKey: () => client.newKey(),
      cancel: async (id, cascade, key) => {
        const body = { outcome: "cancelled", ...(cascade ? { cascade } : {}) };
        await client.act(pathOf(id, "finish"), body, key, TaskCommandResponse);
      },
      reopen: async (id, asked, key) => {
        await client.act(pathOf(id, "reopen"), asked, key, ReopenTaskResponse);
      },
    };
  }, [client]);
}
