import { AgentNameRow, type ViewBody } from "@bazhen/protocol/web";
import { useCallback, useState } from "react";
import type { Async } from "../store/async.ts";
import { useKeptView, useStores, useView } from "../store/hooks.ts";
import { viewRef } from "../store/views.ts";
import { rowReader } from "./rows.ts";

export type { AgentNameRow };

/**
 * What agents are called, by id, ended or not: null for one the daemon never had. One that isn't in
 * it isn't known yet, or can't be read.
 */
export type AgentNames = ReadonlyMap<string, AgentNameRow | null>;

const VIEW = "agent_names";
const nameReader = rowReader(VIEW, AgentNameRow);

/**
 * What the agents `ids` are called: at most 64 of them, as the daemon takes no more. As the ids
 * change, those named before keep their names until the daemon has answered for all.
 */
export function useAgentNames(ids: readonly string[]): Async<AgentNames> {
  const read = nameReader(useStores());
  const asked = [...new Set(ids)].toSorted();
  const key = asked.join(" ");
  const ref = viewRef(VIEW, { ids: asked });
  const select = useCallback(
    ({ lists: { agents = [] } }: ViewBody): AgentNames => {
      const names = new Map<string, AgentNameRow | null>();
      for (const id of key.split(" ")) names.set(id, null);
      for (const raw of agents) {
        const row = read(raw);
        if (row !== null) names.set(row.id, row);
        else if (typeof raw.id === "string") names.delete(raw.id);
      }
      return names;
    },
    [read, key],
  );
  useKeptView(ref);
  const live = useView(ref, select);
  const now = live.status === "loading" ? undefined : live.data;
  const [last, setLast] = useState<AgentNames>();
  if (now !== undefined && now !== last) setLast(now);
  if (last === undefined || now !== undefined) return live;
  return live.status === "error"
    ? { ...live, data: last }
    : { status: "ready", data: last, stale: true };
}
