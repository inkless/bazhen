import type { AgentNameRow, AgentNames } from "../../subjects/agent-names.ts";
import { ended, lampOf } from "../fleet/line.ts";
import type { ReadTask, TaskPageAgent } from "./TaskPage.tsx";

/** What a task's page can say of agents. */
export interface Known {
  /** The fleet's agents by id, or undefined while they can't be read. */
  readonly fleet: ReadonlyMap<string, TaskPageAgent> | undefined;
  /** What the page's agents are called, those that have ended among them; undefined while unread. */
  readonly names: AgentNames | undefined;
}

/** Every agent a task's page names, 61 at most: its lists show 20 rows each. */
export const agentsIn = ({ card, holders, past, notes }: ReadTask): readonly string[] =>
  [...holders, ...past, ...notes, card.finishedBy].flatMap((row) => row?.agentId ?? []);

/**
 * The agent `id`, as the fleet has it or by its name alone; null for one Bazhen has no agent for,
 * undefined for one that can't be named yet.
 */
export const agentOf = (
  id: string,
  { fleet, names }: Known,
): TaskPageAgent | AgentNameRow | null | undefined => fleet?.get(id) ?? names?.get(id);

/** How the agent `id` ended, in a word; null for one that hasn't, or isn't known to have. */
export function endOf(id: string, known: Known): string | null {
  const state = agentOf(id, known)?.state;
  if (state === undefined || !ended(state)) return null;
  return lampOf({ state, activity: null, needsYou: false, startPhase: null, remote: false }).word;
}
