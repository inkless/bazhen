import type { AvailableTaskRow, FinishedTaskRow, HeldTaskRow } from "@bazhen/protocol/web";
import { ago } from "../fleet/fleet.fixture.ts";
import type { TaskAgent, TaskLists } from "./sections.ts";

/** A running agent at work in `lark`, or what `over` makes of it. */
export const taskAgent = (id: string, over: Partial<TaskAgent> = {}): TaskAgent => ({
  id,
  name: id,
  state: "running",
  activity: "working",
  needsYou: false,
  headline: { text: "Writing the merge step's tests; two of five pass.", at: ago(12) },
  startPhase: null,
  stateChangedAt: ago(240),
  project: "lark",
  ...over,
});

/** An open task held by `agents`, of `more` besides that the row doesn't name. */
export const heldTask = (id: string, agents: readonly string[], more = 0): HeldTaskRow => ({
  id,
  title: `Task ${id}`,
  holders: agents.map((agentId) => ({ agentId, role: "worker" })),
  holderCount: agents.length + more,
});

export const availableTask = (id: string, over: Partial<AvailableTaskRow> = {}) => ({
  id,
  title: `Task ${id}`,
  ownerAgentId: null,
  createdAt: ago(3600),
  ...over,
});

export const finishedTask = (id: string, over: Partial<FinishedTaskRow> = {}): FinishedTaskRow => ({
  id,
  title: `Task ${id}`,
  outcome: "done",
  finishedAt: ago(7200),
  ...over,
});

/** The view's lists, each counted as it is long, or what `over` makes of them. */
export function taskLists(over: Partial<TaskLists> = {}): TaskLists {
  const { held = [], available = [], finished = [] } = over;
  return {
    held,
    available,
    finished,
    heldCount: held.length,
    availableCount: available.length,
    finishedCount: finished.length,
    ...over,
  };
}
