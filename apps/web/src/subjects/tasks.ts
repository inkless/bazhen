import {
  AvailableTaskRow,
  FinishedTaskRow,
  HeldTaskRow,
  TasksFields,
  type ViewBody,
} from "@bazhen/protocol/web";
import { useCallback } from "react";
import type { Async } from "../store/async.ts";
import { useStores, useView } from "../store/hooks.ts";
import { viewRef } from "../store/views.ts";
import { fieldsReader, rowReader } from "./rows.ts";

export type { AvailableTaskRow, FinishedTaskRow, HeldTaskRow };

/** The tasks by where they stand. A count is null when this build can't read it. */
export interface Tasks {
  /** The open tasks an agent holds, the oldest first, of `heldCount`. */
  readonly held: readonly HeldTaskRow[];
  /** The open tasks nobody holds, those that wait for none first, of `availableCount`. */
  readonly available: readonly AvailableTaskRow[];
  /** The open tasks put off, the oldest first, of `putOffCount`. */
  readonly putOff: readonly AvailableTaskRow[];
  /** The tasks finished in the last 24 hours, the newest first, of `finishedCount`. */
  readonly finished: readonly FinishedTaskRow[];
  readonly heldCount: number | null;
  readonly availableCount: number | null;
  readonly putOffCount: number | null;
  readonly finishedCount: number | null;
}

/** What a task is called by: its short id, as LK-214, null where the daemon could give none. */
export interface NamedTask {
  readonly shortId: string | null;
  readonly title: string;
}

/** A task as it is named in a line of text: its short id before its title. */
export const taskName = ({ shortId, title }: NamedTask): string =>
  shortId === null ? title : `${shortId} ${title}`;

const VIEW = "work.tasks";
const REF = viewRef(VIEW, {});
const heldReader = rowReader(VIEW, HeldTaskRow);
const availableReader = rowReader(VIEW, AvailableTaskRow);
const finishedReader = rowReader(VIEW, FinishedTaskRow);
const countReader = fieldsReader(VIEW, TasksFields);

/** Every task the daemon lists, rendering again on each change; its rows keep their identity. */
export function useTasks(): Async<Tasks> {
  const stores = useStores();
  const select = useCallback(
    (body: ViewBody): Tasks => {
      const { held = [], available = [], putOff = [], finished = [] } = body.lists;
      const counts = countReader(stores)(body.fields);
      return {
        held: held.flatMap((raw) => heldReader(stores)(raw) ?? []),
        available: available.flatMap((raw) => availableReader(stores)(raw) ?? []),
        putOff: putOff.flatMap((raw) => availableReader(stores)(raw) ?? []),
        finished: finished.flatMap((raw) => finishedReader(stores)(raw) ?? []),
        heldCount: counts?.heldCount ?? null,
        availableCount: counts?.availableCount ?? null,
        putOffCount: counts?.putOffCount ?? null,
        finishedCount: counts?.finishedCount ?? null,
      };
    },
    [stores],
  );
  return useView(REF, select);
}
