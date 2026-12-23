import type { AssignmentEndReason, TaskState } from "@bazhen/protocol/web";
import { Lamp } from "@bazhen/web-ui/Lamp.tsx";
import { StatusChip } from "@bazhen/web-ui/StatusChip.tsx";
import type { Tone } from "@bazhen/web-ui/tone.ts";
import { Fragment, type ReactNode, useId } from "react";
import { RouteLink } from "../../shell/router.tsx";
import { ScrollPane } from "../../shell/ScrollPane.tsx";
import type {
  SubtaskRow,
  TaskHolderRow,
  TaskInFull,
  TaskNoteRow,
  TaskPastRow,
} from "../../subjects/task.ts";
import { lampOf, since } from "../fleet/line.ts";
import type { TaskAgent } from "./sections.ts";
import "./tasks.css";

const STATES: Readonly<Record<TaskState, { tone: Tone; label: string }>> = {
  open: { tone: "accent", label: "Open" },
  done: { tone: "positive", label: "Done" },
  cancelled: { tone: "neutral", label: "Cancelled" },
};

/** Why an agent is no longer on a task. */
const LEFT: Readonly<Record<AssignmentEndReason, string>> = {
  unassigned: "taken off",
  completed: "finished its part",
  task_finished: "on it to the end",
  agent_closed: "closed",
  parent_ended: "ended with its parent",
};

/** The fleet's agents by id, or undefined while they can't be read. */
type Agents = ReadonlyMap<string, TaskAgent> | undefined;

/** A task whose own row this build could read. */
export type ReadTask = TaskInFull & { readonly card: NonNullable<TaskInFull["card"]> };

export type TaskPageProps = {
  task: ReadTask;
  /** The fleet's agents, which name those on the task; left out while they can't be read. */
  agents?: readonly TaskAgent[] | undefined;
  /** The clock the page's ages are counted to. */
  now: number;
  /** Drawn above the task: what went wrong. */
  children?: ReactNode;
};

/** One task: its brief, who is on it, its subtasks and its notes. */
export function TaskPage({ task, agents, now, children }: TaskPageProps) {
  const id = useId();
  const { card, holders, holderCount, past, pastCount } = task;
  const { subtasks, subtaskCount, notes, noteCount } = task;
  const byId = agents && new Map(agents.map((agent) => [agent.id, agent]));
  const open = card.state === "open";
  return (
    <article className="task-page" aria-labelledby={id}>
      <header className="task-board-head">
        <RouteLink to={{ name: "tasks" }} className="task-link">
          Tasks
        </RouteLink>
        <h1 id={id}>{card.title}</h1>
        <StatusChip {...STATES[card.state]} />
      </header>
      <ScrollPane label="The task in full">
        <div className="task-board-body">
          {children}
          <Facts card={card} agents={byId} now={now} />
          <Section title="Brief">
            <p className="task-text">{card.brief}</p>
            {card.briefCut && <Cut what="brief" />}
          </Section>
          {card.note !== null && (
            <Section title="Note it finished with">
              <p className="task-text">{card.note}</p>
              {card.noteCut && <Cut what="note" />}
            </Section>
          )}
          {(open || holders.length > 0 || past.length > 0) && (
            <Section title="On it">
              <Rows
                rows={holders}
                count={holderCount}
                cut={["first", "agents on it"]}
                empty={open ? "No one is on it." : "It has finished, so no one is on it."}
              >
                {(row) => <Holder row={row} agents={byId} />}
              </Rows>
              {past.length > 0 && <Past past={past} count={pastCount} agents={byId} />}
            </Section>
          )}
          {(subtasks.length > 0 || (subtaskCount ?? 0) > 0) && (
            <Section title="Subtasks">
              <Rows rows={subtasks} count={subtaskCount} cut={["oldest", "subtasks"]}>
                {(row) => <Subtask row={row} />}
              </Rows>
            </Section>
          )}
          <Section title="Notes">
            <Rows
              rows={notes}
              count={noteCount}
              cut={["newest", "notes"]}
              empty={open ? "No notes yet." : "No notes."}
            >
              {(row) => <Note row={row} agents={byId} now={now} />}
            </Rows>
          </Section>
        </div>
      </ScrollPane>
    </article>
  );
}

/** Whose it is, what it is part of, and when it was made and finished. */
function Facts({ card, agents, now }: { card: ReadTask["card"]; agents: Agents; now: number }) {
  const { ownerAgentId, parentTaskId, createdAt, finishedAt } = card;
  return (
    <ul className="task-facts" aria-label="About it">
      <li>
        {ownerAgentId === null ? (
          "Yours"
        ) : (
          <>
            Owned by <AgentLink id={ownerAgentId} agents={agents} />
          </>
        )}
      </li>
      {parentTaskId !== null && (
        <li>
          Part of{" "}
          <RouteLink to={{ name: "task", id: parentTaskId }} className="task-link">
            its parent task
          </RouteLink>
        </li>
      )}
      <li>{`Made ${ago(createdAt, now)}`}</li>
      {finishedAt !== null && <li>{`Finished ${ago(finishedAt, now)}`}</li>}
    </ul>
  );
}

function Section({ title, children }: { title: string; children: ReactNode }) {
  const id = useId();
  return (
    <section className="task-section" aria-labelledby={id}>
      <header className="task-section-head">
        <h2 id={id}>{title}</h2>
      </header>
      {children}
    </section>
  );
}

/** Ends a text the daemon cut, as nothing else tells it from a whole one. */
const Cut = ({ what }: { what: "brief" | "note" }) => (
  <p className="task-cut" data-tone="caution">
    {`Cut here: the ${what} is longer than this page can show.`}
  </p>
);

type RowsProps<T> = {
  rows: readonly T[];
  /** How many there are, shown or not; null when that can't be read. */
  count: number | null;
  /** Which end of the list is shown when it is cut short, and what it lists. */
  cut: readonly [end: string, what: string];
  /** Said where there are none. */
  empty?: string;
  children: (row: T) => ReactNode;
};

/** A section's rows, and how many there are when not all are shown. */
function Rows<T extends { id: string }>({ rows, count, cut, empty, children }: RowsProps<T>) {
  const [end, what] = cut;
  const more = count !== null && count > rows.length;
  return (
    <>
      {rows.length > 0 && (
        <ul className="task-rows">
          {rows.map((row) => (
            <li key={row.id}>{children(row)}</li>
          ))}
        </ul>
      )}
      {rows.length === 0 && !more && empty !== undefined && <p>{empty}</p>}
      {more && <p>{`Only the ${end} ${rows.length} of ${count} ${what} are shown.`}</p>}
    </>
  );
}

/** An agent on the task: the row opens it. */
function Holder({ row, agents }: { row: TaskHolderRow; agents: Agents }) {
  const agent = agents?.get(row.agentId);
  const name = agent?.name ?? (agents === undefined ? "An agent" : "An agent that isn't listed");
  const state = agent && lampOf(agent);
  return (
    <div className="task-row">
      <RouteLink
        to={{ name: "agent", id: row.agentId }}
        className="task-row-title"
        label={[name, row.role, state?.word].filter((part) => part !== undefined).join(", ")}
      >
        {name}
      </RouteLink>
      <span className="task-row-under">
        <span className="task-row-who">
          {state && <Lamp state={state.lamp} label={state.word} />}
          {row.role}
        </span>
        {agent?.headline && <span className="task-row-says">{agent.headline.text}</span>}
      </span>
    </div>
  );
}

function Past({
  past,
  count,
  agents,
}: {
  past: readonly TaskPastRow[];
  count: number | null;
  agents: Agents;
}) {
  const more = (count ?? 0) - past.length;
  return (
    <p>
      {"Before: "}
      {past.map(({ id, agentId, role, endReason }, i) => (
        <Fragment key={id}>
          {i > 0 && ", "}
          <AgentLink id={agentId} agents={agents} />
          {` (${endReason === null ? role : `${role}, ${LEFT[endReason]}`})`}
        </Fragment>
      ))}
      {more > 0 && ` and ${more} more`}
    </p>
  );
}

function Subtask({ row }: { row: SubtaskRow }) {
  const { label, tone } = STATES[row.state];
  return (
    <div className="task-row">
      <RouteLink
        to={{ name: "task", id: row.id }}
        className="task-row-title"
        label={`${row.title}, ${label.toLowerCase()}`}
      >
        {row.title}
      </RouteLink>
      <StatusChip tone={tone} label={label} />
    </div>
  );
}

function Note({ row, agents, now }: { row: TaskNoteRow; agents: Agents; now: number }) {
  const { agentId, role, text, textCut, handoff, at } = row;
  return (
    <div className="task-note">
      <p className="task-note-head">
        {agentId === null ? "You" : <AgentLink id={agentId} agents={agents} />}
        {role !== null && <span>{role}</span>}
        {handoff && <StatusChip tone="neutral" label="Handoff" />}
        <span className="task-row-age">{since(at, now)}</span>
      </p>
      <p className="task-text">{text}</p>
      {textCut && <Cut what="note" />}
    </div>
  );
}

function AgentLink({ id, agents }: { id: string; agents: Agents }) {
  return (
    <RouteLink to={{ name: "agent", id }} className="task-link">
      {nameOf(id, agents)}
    </RouteLink>
  );
}

/** An agent by name, or what can be said of one the fleet doesn't list, or that isn't read. */
function nameOf(id: string, agents: Agents): string {
  if (agents === undefined) return "an agent";
  return agents.get(id)?.name ?? "an agent that isn't listed";
}

/** How long ago `at` was, to follow a verb. */
function ago(at: string, now: number): string {
  const passed = since(at, now);
  return passed === "now" ? "just now" : `${passed} ago`;
}
