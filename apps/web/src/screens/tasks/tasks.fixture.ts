import type {
  AvailableTaskRow,
  FinishedTaskRow,
  HeldTaskRow,
  LinkChip,
  ViewBody,
} from "@bazhen/protocol/web";
import type { Tone } from "@bazhen/web-ui/tone.ts";
import type { AgentNameRow, AgentNames } from "../../subjects/agent-names.ts";
import { wireId } from "../../subjects/subjects.fixture.ts";
import type {
  SubtaskRow,
  TaskHolderRow,
  TaskLinkRow,
  TaskNoteRow,
  TaskPastRow,
  TaskWait,
} from "../../subjects/task.ts";
import { ago } from "../fleet/fleet.fixture.ts";
import type { TaskAgent } from "./sections.ts";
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
  remote: false,
  labels: {},
  ...over,
});

/** Agent `n`, which ended as `state` says, by the name an ended agent has. */
export const endedAgent = (n: number, state: AgentNameRow["state"] = "closed"): AgentNameRow => {
  const id = wireId("agent", n);
  return { id, label: `@LK-${n} (${id.slice(-6)})`, state };
};

/** The names of `agents`, and that Bazhen has no agent for each of `unknown`. */
export const namesOf = (agents: readonly AgentNameRow[], ...unknown: number[]): AgentNames =>
  new Map([
    ...agents.map((agent) => [agent.id, agent] as const),
    ...unknown.map((n) => [wireId("agent", n), null] as const),
  ]);

/** The body of the names' view. */
export const namesBody = (...agents: AgentNameRow[]): ViewBody => ({
  fields: {},
  lists: { agents },
});

/** An open task held by `agents`, of `more` besides that the row doesn't name. */
export const heldTask = (id: string, agents: readonly string[], more = 0): HeldTaskRow => ({
  id,
  shortId: null,
  title: `Task ${id}`,
  holders: agents.map((agentId) => ({ agentId, preset: "worker" })),
  holderCount: agents.length + more,
  heldSince: ago(240),
  parentShortId: null,
  project: "lark",
  links: [],
  linkCount: 0,
});

export const availableTask = (id: string, over: Partial<AvailableTaskRow> = {}) => ({
  id,
  shortId: null,
  title: `Task ${id}`,
  createdBy: null,
  createdAt: ago(3600),
  project: null,
  waitsOn: [],
  waitsOnCount: 0,
  links: [],
  linkCount: 0,
  ...over,
});

export const finishedTask = (id: string, over: Partial<FinishedTaskRow> = {}): FinishedTaskRow => ({
  id,
  shortId: null,
  title: `Task ${id}`,
  outcome: "done",
  finishedAt: ago(7200),
  project: null,
  links: [],
  linkCount: 0,
  ...over,
});

/** `row` with `links`, and `more` besides that it doesn't show. */
export const linked = <T extends object>(row: T, links: readonly LinkChip[], more = 0) => ({
  ...row,
  links: [...links],
  linkCount: links.length + more,
});

/** What a pull request is called: its number, as the example links script writes it. */
export const pullName = (number: number) => `#${number}`;

/** A link on a row called `name`, with `labels` and `more` besides that it doesn't show. */
export const linkChip = (name: string, labels: LinkChip["labels"] = [], more = 0): LinkChip => ({
  name,
  labels: [...labels],
  labelCount: labels.length + more,
});

/** A row's link to the pull request `number`, saying `text`. */
export const pullChip = (number: number, text: string, tone: Tone): LinkChip =>
  linkChip(pullName(number), [{ text, tone }]);

/** An open task that is available, with a brief of two lines, or what `over` makes of it. */
export function readTask(
  over: Partial<Omit<ReadTask, "card">> & { card?: Partial<ReadTask["card"]> } = {},
): ReadTask {
  const {
    card,
    links = [],
    holders = [],
    past = [],
    subtasks = [],
    notes = [],
    openBelow = [],
    waitsOn = [],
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
      createdBy: null,
      parentTaskId: null,
      parentShortId: null,
      parentTitle: null,
      project: null,
      lastAgentId: null,
      createdAt: ago(7200),
      finishedAt: null,
      finishedBy: null,
      ...card,
    },
    links,
    linkCount: links.length,
    holders,
    past,
    subtasks,
    notes,
    holderCount: holders.length,
    pastCount: past.length,
    subtaskCount: subtasks.length,
    subtaskDoneCount: subtasks.filter(({ state }) => state === "done").length,
    openBelow,
    openBelowCount: openBelow.length,
    noteCount: notes.length,
    waitsOn,
    waitsOnCount: waitsOn.length,
    ...counts,
  };
}

/** The `n`th link of a task, with nothing said of it, or what `over` makes of it. */
export const linkRow = (n: number, over: Partial<TaskLinkRow> = {}): TaskLinkRow => ({
  id: wireId("link", n),
  address: `https://code.example/lark/pull/${n}`,
  name: null,
  labels: [],
  notReadSince: null,
  ...over,
});

/** Agent `n` on a task, by its `n`th assignment. */
export const holderRow = (n: number, preset: string | null = "worker"): TaskHolderRow => ({
  id: wireId("asgn", n),
  agentId: wireId("agent", n),
  preset,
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

/** The `n`th task, open, as one that another waits for. */
export const waitRow = (n: number, over: Partial<TaskWait> = {}): TaskWait => ({
  id: wireId("task", n),
  shortId: null,
  title: `Task ${n}`,
  stands: "available",
  ...over,
});

/** The person's `n`th note, or what `over` makes of it. */
export const noteRow = (n: number, over: Partial<TaskNoteRow> = {}): TaskNoteRow => ({
  id: String(n),
  agentId: null,
  preset: null,
  text: `Note ${n}`,
  textCut: false,
  at: ago(60 * n),
  ...over,
});

/** The body of the task's view. */
export function taskBody(task: ReadTask): ViewBody {
  const { card, links, holders, past, subtasks, openBelow, notes, waitsOn, ...counts } = task;
  return {
    fields: counts,
    lists: {
      task: [card],
      links: [...links],
      holders: [...holders],
      past: [...past],
      subtasks: [...subtasks],
      openBelow: [...openBelow],
      notes: [...notes],
      waitsOn: [...waitsOn],
    },
  };
}
