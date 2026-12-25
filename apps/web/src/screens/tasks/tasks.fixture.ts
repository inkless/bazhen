import type {
  AvailableTaskRow,
  FinishedTaskRow,
  HeldTaskRow,
  ViewBody,
} from "@bazhen/protocol/web";
import { wireId } from "../../subjects/subjects.fixture.ts";
import type { SubtaskRow, TaskHolderRow, TaskNoteRow, TaskPastRow } from "../../subjects/task.ts";
import { ago } from "../fleet/fleet.fixture.ts";
import type { TaskAgent, TaskLists } from "./sections.ts";
import type { ReadTask, TaskPageAgent } from "./TaskPage.tsx";

/** An agent that has its id for a name, or what `over` makes of it. */
export const taskAgent = (id: string, over: Partial<TaskAgent> = {}): TaskAgent => ({
  id,
  label: `@${id}`,
  ...over,
});

/** A running agent at work, as a task's page says it, or what `over` makes of it. */
export const pageAgent = (id: string, over: Partial<TaskPageAgent> = {}): TaskPageAgent => ({
  ...taskAgent(id),
  state: "running",
  activity: "working",
  needsYou: false,
  headline: { text: "Writing the merge step's tests; two of five pass.", at: ago(12) },
  startPhase: null,
  labels: {},
  ...over,
});

/** An open task held by `agents`, of `more` besides that the row doesn't name. */
export const heldTask = (id: string, agents: readonly string[], more = 0): HeldTaskRow => ({
  id,
  shortId: null,
  title: `Task ${id}`,
  holders: agents.map((agentId) => ({ agentId, role: "worker" })),
  holderCount: agents.length + more,
  heldSince: ago(240),
  parentShortId: null,
  project: "lark",
});

export const availableTask = (id: string, over: Partial<AvailableTaskRow> = {}) => ({
  id,
  shortId: null,
  title: `Task ${id}`,
  ownerAgentId: null,
  createdAt: ago(3600),
  project: null,
  waitsOn: [],
  waitsOnCount: 0,
  ...over,
});

export const finishedTask = (id: string, over: Partial<FinishedTaskRow> = {}): FinishedTaskRow => ({
  id,
  shortId: null,
  title: `Task ${id}`,
  outcome: "done",
  finishedAt: ago(7200),
  project: null,
  ...over,
});

/** The view's lists, each counted as it is long, or what `over` makes of them. */
export function taskLists(over: Partial<TaskLists> = {}): TaskLists {
  const { held = [], available = [], putOff = [], finished = [] } = over;
  return {
    held,
    available,
    putOff,
    finished,
    heldCount: held.length,
    availableCount: available.length,
    putOffCount: putOff.length,
    finishedCount: finished.length,
    ...over,
  };
}

/** An open task that is available, with a brief of two lines, or what `over` makes of it. */
export function readTask(
  over: Partial<Omit<ReadTask, "card">> & { card?: Partial<ReadTask["card"]> } = {},
): ReadTask {
  const {
    card,
    holders = [],
    past = [],
    subtasks = [],
    notes = [],
    openBelow = [],
    ...counts
  } = over;
  return {
    card: {
      id: wireId("task", 1),
      shortId: null,
      title: "Sync conflicts resolve without a reload",
      state: "open",
      stands: "available",
      brief: "Two windows can edit one note.\n\nMerge them as they come in.",
      briefCut: false,
      note: null,
      noteCut: false,
      ownerAgentId: null,
      parentTaskId: null,
      parentShortId: null,
      lastAgentId: null,
      createdAt: ago(7200),
      finishedAt: null,
      ...card,
    },
    holders,
    past,
    subtasks,
    notes,
    holderCount: holders.length,
    pastCount: past.length,
    subtaskCount: subtasks.length,
    openBelow,
    openBelowCount: openBelow.length,
    noteCount: notes.length,
    ...counts,
  };
}

/** Agent `n` on a task, by its `n`th assignment. */
export const holderRow = (n: number, role = "worker"): TaskHolderRow => ({
  id: wireId("asgn", n),
  agentId: wireId("agent", n),
  role,
});

/** Agent `n`, who is no longer on it for `endReason`. */
export const pastRow = (n: number, endReason: TaskPastRow["endReason"]): TaskPastRow => ({
  ...holderRow(n),
  endReason,
});

export const subtaskRow = (n: number, over: Partial<SubtaskRow> = {}): SubtaskRow => ({
  id: wireId("task", n),
  shortId: null,
  title: `Task ${n}`,
  state: "open",
  stands: "available",
  ...over,
});

/** The person's `n`th note, or what `over` makes of it. */
export const noteRow = (n: number, over: Partial<TaskNoteRow> = {}): TaskNoteRow => ({
  id: String(n),
  agentId: null,
  role: null,
  text: `Note ${n}`,
  textCut: false,
  at: ago(60 * n),
  ...over,
});

/** The body of the task's view. */
export function taskBody(task: ReadTask): ViewBody {
  const { card, holders, past, subtasks, openBelow, notes, ...counts } = task;
  return {
    fields: counts,
    lists: {
      task: [card],
      holders: [...holders],
      past: [...past],
      subtasks: [...subtasks],
      openBelow: [...openBelow],
      notes: [...notes],
    },
  };
}
