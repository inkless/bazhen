import {
  AgentListFields,
  AgentListGroup,
  AgentListRow,
  TaskAssignmentRow,
  type ViewBody,
} from "@bazhen/protocol/web";
import { useCallback, useMemo } from "react";
import type { Async } from "../store/async.ts";
import { useStores, useView } from "../store/hooks.ts";
import { viewRef } from "../store/views.ts";
import { fieldsReader, rowReader } from "./rows.ts";

export type { AgentListGroup, AgentListRow };

/** The live agents by project, and the newest ended. A count is null when this build can't read it. */
export interface Fleet {
  /** Each environment's projects, in the order they are listed, with the ids of their agents. */
  readonly groups: readonly AgentListGroup[];
  /** The live agents, in the order `groups` lists them, of `liveCount`. */
  readonly agents: readonly AgentListRow[];
  /** The ended ones, the newest first, of `endedCount`. */
  readonly ended: readonly AgentListRow[];
  readonly liveCount: number | null;
  readonly endedCount: number | null;
}

const VIEW = "agents";
const groupReader = rowReader(VIEW, AgentListGroup);
const agentReader = rowReader(VIEW, AgentListRow);
const countReader = fieldsReader(VIEW, AgentListFields);

/** The most the view shows, not its default of 100: the rail and Go to list every agent they can. */
const MOST_LIVE = 200;

/**
 * The fleet, rendering again on each change; its rows keep their identity. Everything that reads
 * the live agents asks for the defaults, so the page holds them once.
 */
export function useFleet({ live = MOST_LIVE, ended = 0 } = {}): Async<Fleet> {
  const stores = useStores();
  const select = useCallback(
    (body: ViewBody): Fleet => {
      const { groups = [], agents = [], ended: over = [] } = body.lists;
      const counts = countReader(stores)(body.fields);
      return {
        groups: groups.flatMap((raw) => groupReader(stores)(raw) ?? []),
        agents: agents.flatMap((raw) => agentReader(stores)(raw) ?? []),
        ended: over.flatMap((raw) => agentReader(stores)(raw) ?? []),
        liveCount: counts?.liveCount ?? null,
        endedCount: counts?.endedCount ?? null,
      };
    },
    [stores],
  );
  return useView(
    useMemo(() => viewRef(VIEW, { live, ended }), [live, ended]),
    select,
  );
}

const ASSIGNMENTS = "work.assignments";
const ASSIGNMENTS_REF = viewRef(ASSIGNMENTS, {});
const assignmentReader = rowReader(ASSIGNMENTS, TaskAssignmentRow);

/** A task an agent holds: which, and what it is called. */
export type HeldTask = Pick<TaskAssignmentRow, "taskId" | "shortId" | "title">;

const NONE_HELD: ReadonlyMap<string, HeldTask> = new Map();

/**
 * The task each agent holds, by the agent's id, for a screen that draws it on the rows of `beside`.
 * An agent that holds several, or may, has none, as one of them would misname its work. Empty while
 * loading, and where no layer serves tasks; and once the view failed or lost track of its changes,
 * as a task older than its row could mislead. While the connection is down both are as old, so the
 * tasks stay.
 */
export function useAgentTasks(beside: Async<unknown>): ReadonlyMap<string, HeldTask> {
  const stores = useStores();
  const select = useCallback(
    (body: ViewBody): ReadonlyMap<string, HeldTask> => {
      const { assignments: rows = [] } = body.lists;
      // Counted before they are read: a row this build can't read is still a task held.
      const counts = new Map<unknown, number>();
      for (const { agentId } of rows) counts.set(agentId, (counts.get(agentId) ?? 0) + 1);
      // The rows come by agent, so a list cut short may lack more tasks of its last one only.
      const cutAt = body.fields.assignmentCount === rows.length ? undefined : rows.at(-1)?.agentId;
      return new Map(
        rows
          .filter(({ agentId }) => counts.get(agentId) === 1 && agentId !== cutAt)
          .flatMap((raw) => assignmentReader(stores)(raw) ?? [])
          .map((row) => [row.agentId, row]),
      );
    },
    [stores],
  );
  const live = useView(ASSIGNMENTS_REF, select);
  if (live.status === "loading") return NONE_HELD;
  const bothStale = beside.status === "ready" && beside.stale;
  if (live.status === "error" || (live.stale && !bothStale)) return NONE_HELD;
  return live.data ?? NONE_HELD;
}

const NONE: readonly TaskAssignmentRow[] = [];

/** The tasks the agent `by` holds, as far as they are known. */
export function useTasksHeld(by: string): readonly TaskAssignmentRow[] {
  const stores = useStores();
  const select = useCallback(
    (body: ViewBody): readonly TaskAssignmentRow[] =>
      (body.lists.assignments ?? [])
        .filter(({ agentId }) => agentId === by)
        .flatMap((raw) => assignmentReader(stores)(raw) ?? []),
    [stores, by],
  );
  const live = useView(ASSIGNMENTS_REF, select);
  return (live.status === "loading" ? undefined : live.data) ?? NONE;
}
