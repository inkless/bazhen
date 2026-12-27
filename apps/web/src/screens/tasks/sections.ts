import type {
  AgentListRow,
  AvailableTaskRow,
  FinishedTaskRow,
  HeldTaskRow,
  LinkChip,
  TaskStands,
} from "@bazhen/protocol/web";
import { type Project, projectOf } from "../../shell/project.tsx";
import { saidAgent } from "../../subjects/agent-name.tsx";
import type { ListedTask } from "../../subjects/task-list.ts";

/** What a task's row says of an agent holding it: the fleet view's row. */
export type TaskAgent = Pick<AgentListRow, "id" | "label">;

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
  parent?: { id: string; shortId: string | null } | undefined;
};

/** A row, and those of its subtasks drawn under it. */
export type RowGroup = {
  row: BoardRow;
  /** What the task it is a subtask of is called; null for a task that is no subtask. */
  partOf: string | null;
  /** Whether a line leads to it from that task's row, so that it needn't say so in words. */
  isLined: boolean;
  under: readonly RowGroup[];
};

/** How many levels of subtasks are set in, each with lines from its parent, as `tasks.css` draws them. */
const LEVELS_LINED = 3;

/** The task that `row` says it is a subtask of. */
const parentOf = ({ parentTaskId: id, parentShortId }: ListedTask["task"]): BoardRow["parent"] =>
  id === undefined ? undefined : { id, shortId: parentShortId ?? null };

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
  const { id, shortId, title, project, holderCount, heldSince } = task;
  const { links, linkCount } = task;
  const parent = parentOf(task);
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
  put_off: "put off",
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

const freeRow = (task: AvailableTaskRow, says: string | null): BoardRow => ({
  id: task.id,
  shortId: task.shortId,
  title: task.title,
  who: null,
  says,
  at: task.createdAt,
  project: task.project,
  links: task.links,
  linkCount: task.linkCount,
  parent: parentOf(task),
});

const finishedRow = (task: FinishedTaskRow): BoardRow => ({
  id: task.id,
  shortId: task.shortId,
  title: task.title,
  who: null,
  says: null,
  at: task.finishedAt,
  ended: task.outcome,
  project: task.project,
  links: task.links,
  linkCount: task.linkCount,
  parent: parentOf(task),
});

/** The rows of `tasks`. `agents` is undefined while the fleet can't be read. */
export function rowsOf(
  tasks: readonly ListedTask[],
  agents: readonly TaskAgent[] | undefined,
): readonly BoardRow[] {
  const byId = new Map(agents?.map((agent) => [agent.id, agent]));
  return tasks.map((listed) => {
    if (listed.stands === "finished") return finishedRow(listed.task);
    if (listed.stands === "held") return heldRow(listed.task, byId, agents !== undefined);
    const ready = listed.stands === "available" ? "ready to start" : null;
    return freeRow(listed.task, waitOf(listed.task) ?? ready);
  });
}

/**
 * `rows` with each subtask under its parent, where that is among them, and by itself otherwise; each
 * by itself where `isTree` is false.
 */
export function groupsOf(rows: readonly BoardRow[], isTree: boolean): readonly RowGroup[] {
  const listed = new Map(rows.map((row) => [row.id, row]));
  const byParent = Map.groupBy(rows, ({ parent }) =>
    isTree && parent !== undefined && listed.has(parent.id) ? parent.id : null,
  );
  const called = ({ id, shortId }: NonNullable<BoardRow["parent"]>) =>
    shortId ?? listed.get(id)?.title ?? "another task";
  const under = (parent: string | null, level: number): readonly RowGroup[] =>
    (byParent.get(parent) ?? []).map((row) => ({
      row,
      partOf: row.parent === undefined ? null : called(row.parent),
      isLined: level > 0 && level <= LEVELS_LINED,
      under: under(row.id, level + 1),
    }));
  return under(null, 0);
}

/** What the board's switch says of a project. */
export type BoardProject = Pick<Project, "id" | "name" | "isNone">;

/** What a row says of its project, none for a task in none. A finished one keeps the name it had. */
export function projectSaid({ project, ended }: BoardRow, projects: readonly BoardProject[]) {
  const found = projectOf(projects, project);
  if (found === undefined || (found.isNone && ended !== undefined)) return project;
  return found.isNone ? null : found.name;
}
