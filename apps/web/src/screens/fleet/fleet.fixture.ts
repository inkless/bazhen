import type { AgentListRow, ViewBody } from "@bazhen/protocol/web";
import { wireId } from "../../subjects/subjects.fixture.ts";
import type { FleetRow } from "./line.ts";

/** The clock the fixtures' times are counted to. */
export const NOW = Date.parse("2026-12-20T10:05:00Z");

/** `seconds` before `NOW`, as the protocol writes a time. */
export const ago = (seconds: number) => new Date(NOW - seconds * 1000).toISOString();

/** A running agent at work, or what `over` makes of it. */
export function fleetLine(id: string, over: Partial<FleetRow> = {}): FleetRow {
  return {
    id,
    label: `@${over.name ?? id}`,
    name: id,
    harness: "claude-code",
    project: "lark",
    state: "running",
    activity: "working",
    needsYou: false,
    startPhase: null,
    labels: { role: "worker" },
    headline: { text: "Writing the merge step's tests; two of five pass.", at: ago(12) },
    stateChangedAt: ago(240),
    contextUsedPercent: 41,
    model: "Opus 5.6",
    ...over,
  };
}

/** The fleet view's row of `n`th running agent, or what `over` makes of it. */
export const wireAgent = (n: number, over: Partial<AgentListRow> = {}): AgentListRow => ({
  ...fleetLine(wireId("agent", n), { name: over.name ?? `lark-${n}` }),
  state: "running",
  shells: { total: 0, busy: 0 },
  startOverdueAt: null,
  startPhase: null,
  ...over,
});

/** A body of the fleet view: `agents` by their projects, in the order they come, and `ended`. */
export function fleetBody(
  agents: readonly AgentListRow[],
  ended: readonly AgentListRow[] = [],
  { liveCount = agents.length, endedCount = ended.length } = {},
): ViewBody {
  const projects = [...new Set(agents.map((agent) => agent.project))];
  const groups = projects.map((project) => ({
    id: `group_${project}`,
    environmentId: wireId("env", 1),
    project,
    agentIds: agents.filter((agent) => agent.project === project).map((agent) => agent.id),
  }));
  return {
    fields: { liveCount, endedCount },
    lists: { groups, agents: [...agents], ended: [...ended] },
  };
}

/**
 * A body of the work layer's assignments: each agent, by number, with the title of its task, and
 * the short id of those `shortIds` gives one.
 */
export const tasksBody = (
  titles: Readonly<Record<number, string>>,
  shortIds: Readonly<Record<number, string>> = {},
): ViewBody => {
  const assignments = Object.entries(titles).map(([n, title]) => ({
    id: wireId("asgn", Number(n)),
    agentId: wireId("agent", Number(n)),
    taskId: wireId("task", Number(n)),
    shortId: shortIds[Number(n)] ?? null,
    title,
    role: "worker",
  }));
  const count = assignments.length;
  return { fields: { openTasks: count, assignmentCount: count }, lists: { assignments } };
};
