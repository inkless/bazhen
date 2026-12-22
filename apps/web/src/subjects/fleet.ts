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

/** The most live agents the view shows. */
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

const NO_TITLES: ReadonlyMap<string, string> = new Map();

/**
 * The title of the task each agent holds, by the agent's id. An agent that holds several has none,
 * as one of them would misname its work. Empty while loading, and where no layer serves tasks.
 */
export function useTaskTitles(): ReadonlyMap<string, string> {
  const stores = useStores();
  const select = useCallback(
    (body: ViewBody): ReadonlyMap<string, string> => {
      const held = (body.lists.assignments ?? []).flatMap(
        (raw) => assignmentReader(stores)(raw) ?? [],
      );
      const counts = new Map<string, number>();
      for (const { agentId } of held) counts.set(agentId, (counts.get(agentId) ?? 0) + 1);
      return new Map(
        held
          .filter(({ agentId }) => counts.get(agentId) === 1)
          .map(({ agentId, title }) => [agentId, title]),
      );
    },
    [stores],
  );
  const live = useView(ASSIGNMENTS_REF, select);
  return (live.status === "loading" ? undefined : live.data) ?? NO_TITLES;
}
