import type {
  AgentListRow,
  AvailableTaskRow,
  FinishedTaskRow,
  HeldTaskRow,
  TaskStands,
  TasksFields,
  TasksLists,
} from "@bazhen/protocol/web";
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
  | "labels"
>;

export type SectionId = "needs" | "progress" | "available" | "backlog" | "done";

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
  /** How a finished task ended, which its age then follows. */
  ended?: FinishedTaskRow["outcome"];
  /** The project it is part of; null for one in none. */
  project: string | null;
  /** The task it is a subtask of, listed or not. */
  parent?: string | undefined;
};

/** A row, and those of its subtasks drawn under it. */
export type RowGroup = { row: BoardRow; under: readonly RowGroup[] };

export type BoardSection = {
  id: SectionId;
  rows: readonly BoardRow[];
  /** Whether its rows are surely all there are, so that it may say it has none. */
  isWhole: boolean;
  /**
   * How many tasks of every project its list was read from, of how many there are; null for all.
   * Needs you leaves it to In progress, which is of the same list.
   */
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
  const { id, title, project, holderCount, parentTaskId: parent } = task;
  if (lead === undefined) {
    const who = unnamed(holderCount, fleetRead);
    return { id, title, who, lead: null, says: null, at: null, project, parent };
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
    project,
    parent,
  };
}

const STANDS: Readonly<Record<TaskStands, string>> = {
  held: "in progress",
  available: "available",
  put_off: "in the backlog",
};

/**
 * What a task nobody holds waits for, and how each stands; null for nothing. `needs` are the tasks
 * that need you.
 */
function waitOf({ waitsOn, waitsOnCount }: AvailableTaskRow, needs: ReadonlySet<string>) {
  if (waitsOnCount === 0) return null;
  const named = waitsOn.map(
    ({ id, title, stands }) => `${title} (${needs.has(id) ? "needs you" : STANDS[stands]})`,
  );
  const rest = waitsOnCount - named.length;
  return `waits on ${named.join(", ")}${rest > 0 ? ` and ${rest} more` : ""}`;
}

const freeRow = (task: AvailableTaskRow, says: string): BoardRow => ({
  id: task.id,
  title: task.title,
  who: null,
  lead: null,
  says,
  at: task.createdAt,
  project: task.project,
});

const cutOf = (read: number, count: number | null) =>
  count !== null && count > read ? { read, of: count } : null;

/** `rows` with each subtask under its parent, where that is among them, and by itself otherwise. */
export function groupsOf(rows: readonly BoardRow[]): readonly RowGroup[] {
  const listed = new Set(rows.map(({ id }) => id));
  const byParent = Map.groupBy(rows, ({ parent }) =>
    parent !== undefined && listed.has(parent) ? parent : null,
  );
  const under = (parent: string | null): readonly RowGroup[] =>
    (byParent.get(parent) ?? []).map((row) => ({ row, under: under(row.id) }));
  return under(null);
}

const section = (
  id: SectionId,
  rows: readonly BoardRow[],
  cut: BoardSection["cut"],
): BoardSection => ({
  id,
  rows,
  isWhole: cut === null,
  cut,
  unplaced: rows.filter((row) => row.project === null).length,
});

/**
 * The board's sections, in the order they are drawn, of every project; the backlog is drawn within
 * Available. `agents` is undefined while the fleet can't be read. `isStale` says that either may
 * have changed since it was read.
 */
export function boardSections(
  tasks: TaskLists,
  agents: readonly TaskAgent[] | undefined,
  isStale = false,
): readonly BoardSection[] {
  const byId = new Map(agents?.map((agent) => [agent.id, agent]));
  const held = tasks.held.map((task) => heldRow(task, byId, agents !== undefined));
  const heldCut = cutOf(tasks.held.length, tasks.heldCount);
  const { needs = [], progress = [] } = Object.groupBy(held, ({ lead }) =>
    lead?.lamp === "needs-you" ? "needs" : "progress",
  );
  const waiting = new Set(needs.map(({ id }) => id));
  const isKnown = ({ id, holders, holderCount }: HeldTaskRow) =>
    waiting.has(id) ||
    (holders.length === holderCount && holders.every(({ agentId }) => byId.has(agentId)));
  return [
    {
      ...section("needs", needs, null),
      isWhole: !isStale && heldCut === null && tasks.held.every(isKnown),
    },
    section("progress", progress, heldCut),
    section(
      "available",
      tasks.available.map((task) => freeRow(task, waitOf(task, waiting) ?? "ready to start")),
      cutOf(tasks.available.length, tasks.availableCount),
    ),
    section(
      "backlog",
      tasks.putOff.map((task) =>
        freeRow(task, ["in the backlog", waitOf(task, waiting) ?? []].flat().join(", ")),
      ),
      cutOf(tasks.putOff.length, tasks.putOffCount),
    ),
    section(
      "done",
      tasks.finished.map(({ id, title, outcome, finishedAt, project }) => ({
        id,
        title,
        who: null,
        lead: null,
        says: null,
        at: finishedAt,
        ended: outcome,
        project,
      })),
      cutOf(tasks.finished.length, tasks.finishedCount),
    ),
  ];
}

/** The projects the board's tasks are part of, by name, and `startsIn` with them. */
export function projectsOf(
  sections: readonly BoardSection[],
  startsIn?: string,
): readonly string[] {
  const names = sections.flatMap(({ rows }) => rows.flatMap(({ project }) => project ?? []));
  return [...new Set(startsIn === undefined ? names : [startsIn, ...names])].toSorted((a, b) =>
    a.localeCompare(b),
  );
}

/** The sections with only the tasks of `project`. */
export const scopedTo = (
  sections: readonly BoardSection[],
  project: string,
): readonly BoardSection[] =>
  sections.map((each) => ({
    ...each,
    rows: each.rows.filter((row) => row.project === project),
  }));
