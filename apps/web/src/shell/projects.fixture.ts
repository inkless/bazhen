import type { AgentListRow, ViewBody } from "@bazhen/protocol/web";
import { wireId } from "../subjects/subjects.fixture.ts";

/** Projects by name, in the fleet's order, each with the numbers of its live agents. */
export type Groups = readonly (readonly [project: string, agents: readonly number[]])[];

const row = (n: number, project: string, needsYou: boolean): AgentListRow => ({
  id: wireId("agent", n),
  label: `agent-${n}`,
  name: `agent-${n}`,
  project,
  harness: "claude-code",
  state: "running",
  activity: "working",
  needsYou,
  shells: { total: 0, busy: 0 },
  startOverdueAt: null,
  startPhase: null,
  headline: null,
  stateChangedAt: "2026-12-20T10:00:00.000Z",
  contextUsedPercent: null,
  labels: {},
});

/**
 * The fleet view's body with `groups`, the agents numbered in `needing` waiting on the person, and
 * `unread` more live that it leaves out.
 */
export const projectsBody = (
  groups: Groups,
  needing: readonly number[] = [],
  unread = 0,
): ViewBody => ({
  fields: { liveCount: groups.flatMap(([, ns]) => ns).length + unread, endedCount: 0 },
  lists: {
    groups: groups.map(([project, ns]) => ({
      id: `grp_${project}`,
      environmentId: wireId("env", 1),
      project,
      agentIds: ns.map((n) => wireId("agent", n)),
    })),
    agents: groups.flatMap(([project, ns]) => ns.map((n) => row(n, project, needing.includes(n)))),
    ended: [],
  },
});
