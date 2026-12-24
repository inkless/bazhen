import {
  AssignTaskResponse,
  type CreateTaskRequest,
  CreateTaskResponse,
  type Grant,
  OpenBelowRow,
  type ReopenTaskRequest,
  ReopenTaskResponse,
  SubtaskRow,
  TaskCard,
  TaskCommandResponse,
  TaskHolderRow,
  TaskNoteRow,
  type TaskOutcome,
  TaskPageFields,
  TaskPastRow,
  type ViewBody,
} from "@bazhen/protocol/web";
import { useCallback, useMemo } from "react";
import type { Async } from "../store/async.ts";
import { useStores, useView } from "../store/hooks.ts";
import { viewRef } from "../store/views.ts";
import { fieldsReader, rowReader } from "./rows.ts";

export type { OpenBelowRow, SubtaskRow, TaskCard, TaskHolderRow, TaskNoteRow, TaskPastRow };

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
  /** The open tasks under it at any depth, which must end before it is done, of `openBelowCount`. */
  readonly openBelow: readonly OpenBelowRow[];
  readonly openBelowCount: number | null;
  /** Its notes, the newest first, of `noteCount`. */
  readonly notes: readonly TaskNoteRow[];
  readonly noteCount: number | null;
}

const VIEW = "work.task";
const cardReader = rowReader(VIEW, TaskCard);
const holderReader = rowReader(VIEW, TaskHolderRow);
const pastReader = rowReader(VIEW, TaskPastRow);
const subtaskReader = rowReader(VIEW, SubtaskRow);
const openBelowReader = rowReader(VIEW, OpenBelowRow);
const noteReader = rowReader(VIEW, TaskNoteRow);
const countReader = fieldsReader(VIEW, TaskPageFields);

/** One task, rendering again on each change; its rows keep their identity. */
export function useTask(id: string): Async<TaskInFull> {
  const stores = useStores();
  const select = useCallback(
    (body: ViewBody): TaskInFull => {
      const {
        task = [],
        holders = [],
        past = [],
        subtasks = [],
        notes = [],
        openBelow = [],
      } = body.lists;
      const counts = countReader(stores)(body.fields);
      return {
        card: task.map(cardReader(stores))[0] ?? null,
        holders: holders.flatMap((raw) => holderReader(stores)(raw) ?? []),
        holderCount: counts?.holderCount ?? null,
        past: past.flatMap((raw) => pastReader(stores)(raw) ?? []),
        pastCount: counts?.pastCount ?? null,
        subtasks: subtasks.flatMap((raw) => subtaskReader(stores)(raw) ?? []),
        subtaskCount: counts?.subtaskCount ?? null,
        openBelow: openBelow.flatMap((raw) => openBelowReader(stores)(raw) ?? []),
        openBelowCount: counts?.openBelowCount ?? null,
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

/** A new task: its title and brief, and the agent it is given to in a role, if one is. */
export type TaskAsked = Pick<CreateTaskRequest, "title" | "brief" | "assign">;

/** Whom an ended task is opened again for, and what should change, if anything is said of it. */
export type ReopenAsked = Pick<ReopenTaskRequest, "agentId" | "note">;

/**
 * What the person can do to a task. Each posts once under the key given, which a try again gives
 * again so it can't happen twice, and rejects with a ProblemError; the view says what came of it.
 */
export interface TaskActions {
  newKey(): string;
  /** Makes a task, and gives its id. */
  create(asked: TaskAsked, key: string): Promise<string>;
  assign(id: string, to: Grant, key: string): Promise<void>;
  /** Takes an agent off it, by its assignment. */
  unassign(id: string, assignmentId: string, key: string): Promise<void>;
  /** Ends it. `cascade` cancels the open tasks under it too, which else refuse the cancel. */
  finish(id: string, outcome: TaskOutcome, cascade: boolean, key: string): Promise<void>;
  /** Opens an ended one again, in the role the daemon picks. */
  reopen(id: string, asked: ReopenAsked, key: string): Promise<void>;
}

export function useTaskActions(): TaskActions {
  const { client } = useStores();
  return useMemo(() => {
    const pathOf = (id: string, verb: string) => `/v1/tasks/${encodeURIComponent(id)}/${verb}`;
    return {
      newKey: () => client.newKey(),
      create: async (asked, key) =>
        (await client.act("/v1/tasks", asked, key, CreateTaskResponse)).taskId,
      assign: async (id, to, key) => {
        await client.act(pathOf(id, "assign"), to, key, AssignTaskResponse);
      },
      unassign: async (id, assignmentId, key) => {
        await client.act(pathOf(id, "unassign"), { assignmentId }, key, TaskCommandResponse);
      },
      finish: async (id, outcome, cascade, key) => {
        const body = { outcome, ...(cascade ? { cascade } : {}) };
        await client.act(pathOf(id, "finish"), body, key, TaskCommandResponse);
      },
      reopen: async (id, asked, key) => {
        await client.act(pathOf(id, "reopen"), asked, key, ReopenTaskResponse);
      },
    };
  }, [client]);
}
