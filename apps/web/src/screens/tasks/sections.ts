import type { AgentListRow, HeldTaskRow, TasksFields, TasksLists } from "@bazhen/protocol/web";
import type { LampState } from "@bazhen/web-ui/tone.ts";
import { changedAt, lampOf } from "../fleet/line.ts";

/** The tasks as `work.tasks` lists them. A count is null when this build can't read it. */
export type TaskLists = { readonly [K in keyof TasksLists]: readonly TasksLists[K][number][] } & {
  readonly [K in keyof TasksFields]: number | null;
};

/** What a task's row says of an agent holding it: the fleet view's row. */
export type TaskAgent = Pick<
  AgentListRow,
  | "id"
  | "name"
  | "state"
  | "startPhase"
  | "activity"
  | "needsYou"
  | "headline"
  | "stateChangedAt"
  | "project"
  | "labels"
>;

export type SectionId = "working" | "free" | "done";

export type BoardRow = {
  id: string;
  title: string;
  /** Who holds it, in words; null for a task nobody holds. */
  who: string | null;
  /** The state of the agent the row leads with; null with none listed. */
  lead: { lamp: LampState; word: string } | null;
  /** The line under the title. */
  says: string | null;
  /** The time the row's age is counted from; null when it isn't known. */
  at: string | null;
  /** The project the task is placed in; null when nothing names one. */
  project: string | null;
  /** The task it is a subtask of, listed or not. */
  parent?: string | undefined;
};

/** A row, and those of its subtasks drawn under it. */
export type RowGroup = { row: BoardRow; under: readonly RowGroup[] };

export type BoardSection = {
  id: SectionId;
  rows: readonly BoardRow[];
  /** How many tasks of every project its list was read from, of how many there are; null for all. */
  cut: { read: number; of: number } | null;
  /** How many of its tasks name no project, so a board of one project leaves them out. */
  unplaced: number;
};

/** What holds a task when no listed agent does. The fleet may be unread, or lack the agent. */
function unnamed(count: number, fleetRead: boolean): string {
  if (!fleetRead) return count === 1 ? "An agent" : `${count} agents`;
  return count === 1 ? "An agent that isn't listed" : `${count} agents that aren't listed`;
}

function heldRow(
  task: HeldTaskRow,
  agents: ReadonlyMap<string, TaskAgent>,
  fleetRead: boolean,
): BoardRow {
  const listed = task.holders.flatMap(({ agentId }) => agents.get(agentId) ?? []);
  const lead = listed.find((agent) => lampOf(agent).lamp === "needs-you") ?? listed[0];
  const { id, title, holderCount, parentTaskId: parent } = task;
  if (lead === undefined) {
    const who = unnamed(holderCount, fleetRead);
    return { id, title, who, lead: null, says: null, at: null, project: null, parent };
  }
  const names = [lead, ...listed.filter((agent) => agent !== lead)].map(({ name }) => name);
  const rest = holderCount - names.length;
  return {
    id,
    title,
    who: names.join(", ") + (rest > 0 ? ` and ${rest} more` : ""),
    lead: lampOf(lead),
    says: lead.headline?.text ?? null,
    at: changedAt(lead),
    project: lead.project,
    parent,
  };
}

const cutOf = (read: number, count: number | null) =>
  count !== null && count > read ? { read, of: count } : null;

const needs = (row: BoardRow) => row.lead?.lamp === "needs-you";

const groupNeeds = ({ row, under }: RowGroup): boolean => needs(row) || under.some(groupNeeds);

/**
 * `rows` with each subtask under its parent, where that is among them, and by itself otherwise. The
 * groups that need you, by any row in them, come first.
 */
export function groupsOf(rows: readonly BoardRow[]): readonly RowGroup[] {
  const listed = new Set(rows.map(({ id }) => id));
  const byParent = Map.groupBy(rows, ({ parent }) =>
    parent !== undefined && listed.has(parent) ? parent : null,
  );
  const under = (parent: string | null): readonly RowGroup[] =>
    (byParent.get(parent) ?? [])
      .map((row) => ({ row, under: under(row.id) }))
      .toSorted((a, b) => Number(groupNeeds(b)) - Number(groupNeeds(a)));
  return under(null);
}

const section = (
  id: SectionId,
  rows: readonly BoardRow[],
  cut: BoardSection["cut"],
): BoardSection => ({
  id,
  rows,
  cut,
  unplaced: rows.filter((row) => row.project === null).length,
});

/**
 * The board's sections, in the order they are drawn, of every project. `agents` is undefined while
 * the fleet can't be read.
 */
export function boardSections(
  tasks: TaskLists,
  agents: readonly TaskAgent[] | undefined,
): readonly BoardSection[] {
  const byId = new Map(agents?.map((agent) => [agent.id, agent]));
  const held = tasks.held.map((task) => heldRow(task, byId, agents !== undefined));
  return [
    section("working", held, cutOf(tasks.held.length, tasks.heldCount)),
    section(
      "free",
      tasks.available.map(({ id, title, ownerAgentId, createdAt }) => ({
        id,
        title,
        who: null,
        lead: null,
        says: "ready to start",
        at: createdAt,
        project: (ownerAgentId === null ? undefined : byId.get(ownerAgentId))?.project ?? null,
      })),
      cutOf(tasks.available.length, tasks.availableCount),
    ),
    section(
      "done",
      tasks.finished.map(({ id, title, outcome, finishedAt }) => ({
        id,
        title,
        who: null,
        lead: null,
        says: outcome === "cancelled" ? "cancelled" : null,
        at: finishedAt,
        project: null,
      })),
      cutOf(tasks.finished.length, tasks.finishedCount),
    ),
  ];
}

/** The projects the board's tasks are placed in, by name. */
export function projectsOf(sections: readonly BoardSection[]): readonly string[] {
  const names = sections.flatMap(({ rows }) => rows.flatMap(({ project }) => project ?? []));
  return [...new Set(names)].toSorted((a, b) => a.localeCompare(b));
}

/** The sections with only the tasks placed in `project`. */
export const scopedTo = (
  sections: readonly BoardSection[],
  project: string,
): readonly BoardSection[] =>
  sections.map((each) => ({
    ...each,
    rows: each.rows.filter((row) => row.project === project),
  }));
