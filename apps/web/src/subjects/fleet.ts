import {
  AgentListFields,
  AgentListGroup,
  AgentListRow,
  AssignmentsFields,
  TaskAssignmentRow,
  type ViewBody,
} from "@bazhen/protocol/web";
import { useCallback, useMemo } from "react";
import type { Async } from "../store/async.ts";
import { useKeptView, useStores, useView } from "../store/hooks.ts";
import { viewRef } from "../store/views.ts";
import { fieldsReader, rowReader } from "./rows.ts";

export type { AgentListGroup, AgentListRow };

/** The live agents by project. */
export interface Fleet {
  /** Each environment's projects, in the order they are listed, with the ids of their agents. */
  readonly groups: readonly AgentListGroup[];
  /** The live agents, in the order `groups` lists them. */
  readonly agents: readonly AgentListRow[];
  /** How many there are; null when this build can't read it. */
  readonly liveCount: number | null;
}

const VIEW = "agents";
const groupReader = rowReader(VIEW, AgentListGroup);
const agentReader = rowReader(VIEW, AgentListRow);
const countReader = fieldsReader(VIEW, AgentListFields);

/** The most the view shows, not its default of 100: the rail and Go to list every agent they can. */
const MOST_LIVE = 200;
const FLEET_REF = viewRef(VIEW, { live: MOST_LIVE });

/**
 * The fleet, rendering again on each change; its rows keep their identity. Everything asks for it
 * alike, so the page holds it once.
 */
export function useFleet(): Async<Fleet> {
  const stores = useStores();
  const select = useCallback(
    (body: ViewBody): Fleet => {
      const { groups = [], agents = [] } = body.lists;
      return {
        groups: groups.flatMap((raw) => groupReader(stores)(raw) ?? []),
        agents: agents.flatMap((raw) => agentReader(stores)(raw) ?? []),
        liveCount: countReader(stores)(body.fields)?.liveCount ?? null,
      };
    },
    [stores],
  );
  return useView(FLEET_REF, select);
}

const ASSIGNMENTS = "work.assignments";
const ASSIGNMENTS_REF = viewRef(ASSIGNMENTS, {});
const assignmentReader = rowReader(ASSIGNMENTS, TaskAssignmentRow);
const lastReader = fieldsReader(ASSIGNMENTS, AssignmentsFields);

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

/** The agents on a task, and whether those are known to be all. */
export interface AgentsOn {
  readonly ids: ReadonlySet<string>;
  readonly areAll: boolean;
}

const NOT_KNOWN: AgentsOn = { ids: new Set(), areAll: false };

/** The agents on the task `taskId`, also those that hold others too. */
export function useAgentsOn(taskId: string | null): AgentsOn {
  const select = useCallback(
    ({ lists: { assignments: rows = [] }, fields }: ViewBody): AgentsOn => ({
      ids: new Set(
        rows.filter((row) => row.taskId === taskId).map(({ agentId }) => String(agentId)),
      ),
      areAll: fields.assignmentCount === rows.length,
    }),
    [taskId],
  );
  const live = useView(ASSIGNMENTS_REF, select);
  if (live.status !== "ready") return NOT_KNOWN;
  return live.stale ? { ...live.data, areAll: false } : live.data;
}

/** What an agent has worked on, as far as this build can read it. */
export interface TasksOf {
  /** The tasks it holds, in the order they were given. */
  readonly held: readonly TaskAssignmentRow[];
  /** The one whose work it finished last, where it holds none. */
  readonly last: TaskAssignmentRow | null;
}

/** The tasks of the agent `agent`. */
export function useTasksOf(agent: string): Async<TasksOf> {
  const stores = useStores();
  const select = useCallback(
    (body: ViewBody): TasksOf => ({
      held: (body.lists.assignments ?? []).flatMap((raw) => assignmentReader(stores)(raw) ?? []),
      last: lastReader(stores)(body.fields)?.last ?? null,
    }),
    [stores],
  );
  const ref = useMemo(() => viewRef(ASSIGNMENTS, { agent }), [agent]);
  useKeptView(ref);
  return useView(ref, select);
}
