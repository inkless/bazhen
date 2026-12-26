import type {
  AgentListRow,
  AvailableTaskRow,
  FinishedTaskRow,
  HeldTaskRow,
  LinkChip,
  TaskStands,
  TasksFields,
  TasksLists,
} from "@bazhen/protocol/web";
import { type Project, projectOf } from "../../shell/project.tsx";
import { saidAgent } from "../../subjects/agent-name.tsx";

/** The tasks as `work.tasks` lists them. A count is null when this build can't read it. */
export type TaskLists = { readonly [K in keyof TasksLists]: readonly TasksLists[K][number][] } & {
  readonly [K in keyof TasksFields]: number | null;
};

/** What a task's row says of an agent holding it: the fleet view's row. */
export type TaskAgent = Pick<AgentListRow, "id" | "label">;

export type SectionId = "progress" | "available" | "backlog" | "done";

export type BoardRow = {
  id: string;
  /** As LK-214; null for one the daemon could give none. */
  shortId: string | null;
  title: string;
  /** Who holds it, as it is drawn and as it is read out; null for a task nobody holds. */
  who: { drawn: string; said: string } | null;
  /** The line under the title. */
  says: string | null;
  /** The time the row's age is counted from; null when it isn't known. */
  at: string | null;
  /** How a finished task ended, which its age then follows. */
  ended?: FinishedTaskRow["outcome"];
  /** The project it is part of; null for one in none. */
  project: string | null;
  /** The first of its links, of `linkCount`. */
  links: readonly LinkChip[];
  linkCount: number;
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
  const labels = task.holders.flatMap(({ agentId }) => agents.get(agentId)?.label ?? []);
  const { id, shortId, title, project, holderCount, heldSince, parentTaskId: parent } = task;
  const { links, linkCount } = task;
  const rest = holderCount - labels.length;
  const listed = (names: readonly string[]) =>
    names.length === 0
      ? unnamed(holderCount, fleetRead)
      : names.join(", ") + (rest > 0 ? ` and ${rest} more` : "");
  const who = { drawn: listed(labels), said: listed(labels.map(saidAgent)) };
  return { id, shortId, title, who, says: null, at: heldSince, project, links, linkCount, parent };
}

const STANDS: Readonly<Record<TaskStands, string>> = {
  held: "in progress",
  available: "available",
  put_off: "in the backlog",
};

/** What a task nobody holds waits for, and how each stands; null for nothing. */
function waitOf({ waitsOn, waitsOnCount }: AvailableTaskRow) {
  if (waitsOnCount === 0) return null;
  const named = waitsOn.map(
    ({ shortId, title, stands }) => `${shortId ?? title} (${STANDS[stands]})`,
  );
  const rest = waitsOnCount - named.length;
  return `waits on ${named.join(", ")}${rest > 0 ? ` and ${rest} more` : ""}`;
}

const freeRow = (task: AvailableTaskRow, says: string): BoardRow => ({
  id: task.id,
  shortId: task.shortId,
  title: task.title,
  who: null,
  says,
  at: task.createdAt,
  project: task.project,
  links: task.links,
  linkCount: task.linkCount,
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
  cut,
});

/**
 * The board's sections, in the order they are drawn, of every project; the backlog is drawn within
 * Available. `agents` is undefined while the fleet can't be read.
 */
export function boardSections(
  tasks: TaskLists,
  agents: readonly TaskAgent[] | undefined,
): readonly BoardSection[] {
  const byId = new Map(agents?.map((agent) => [agent.id, agent]));
  return [
    section(
      "progress",
      tasks.held.map((task) => heldRow(task, byId, agents !== undefined)),
      cutOf(tasks.held.length, tasks.heldCount),
    ),
    section(
      "available",
      tasks.available.map((task) => freeRow(task, waitOf(task) ?? "ready to start")),
      cutOf(tasks.available.length, tasks.availableCount),
    ),
    section(
      "backlog",
      tasks.putOff.map((task) =>
        freeRow(task, ["in the backlog", waitOf(task) ?? []].flat().join(", ")),
      ),
      cutOf(tasks.putOff.length, tasks.putOffCount),
    ),
    section(
      "done",
      tasks.finished.map(
        ({ id, shortId, title, outcome, finishedAt, project, links, linkCount }) => ({
          id,
          shortId,
          title,
          who: null,
          says: null,
          at: finishedAt,
          ended: outcome,
          project,
          links,
          linkCount,
        }),
      ),
      cutOf(tasks.finished.length, tasks.finishedCount),
    ),
  ];
}

/** What the board's switch says of a project. */
export type BoardProject = Pick<Project, "id" | "name" | "isNone">;

/** Those of `projects`, in their order, that the board's tasks are in, and `startsIn` with them. */
export function projectsOf(
  sections: readonly BoardSection[],
  projects: readonly BoardProject[],
  startsIn?: string,
): readonly BoardProject[] {
  const ids = new Set(
    sections.flatMap(({ rows }) => rows.map(({ project }) => projectOf(projects, project)?.id)),
  );
  return projects.filter(({ id }) => id === startsIn || ids.has(id));
}

/** The sections with only the tasks of the one of `projects` with `id`. */
export const scopedTo = (
  sections: readonly BoardSection[],
  projects: readonly BoardProject[],
  id: string,
): readonly BoardSection[] =>
  sections.map((each) => ({
    ...each,
    rows: each.rows.filter((row) => projectOf(projects, row.project)?.id === id),
  }));

/** What a row says of its project, none for a task in none. A finished one keeps the name it had. */
export function projectSaid({ project, ended }: BoardRow, projects: readonly BoardProject[]) {
  const found = projectOf(projects, project);
  if (found === undefined || (found.isNone && ended !== undefined)) return project;
  return found.isNone ? null : found.name;
}
