import type { AgentListRow, AssignmentEndReason, TaskStands } from "@bazhen/protocol/web";
import { Lamp } from "@bazhen/web-ui/Lamp.tsx";
import { StatusChip } from "@bazhen/web-ui/StatusChip.tsx";
import type { Tone } from "@bazhen/web-ui/tone.ts";
import { Fragment, type ReactNode, useId } from "react";
import { RouteLink } from "../../shell/router.tsx";
import { taskRoute } from "../../shell/routes.ts";
import { ScrollPane } from "../../shell/ScrollPane.tsx";
import { AgentLabel, saidAgent } from "../../subjects/agent-name.tsx";
import type {
  SubtaskRow,
  TaskHolderRow,
  TaskInFull,
  TaskLinkRow,
  TaskNoteRow,
  TaskPastRow,
} from "../../subjects/task.ts";
import type { FolderFiles, Read } from "../../subjects/task-files.ts";
import { taskName } from "../../subjects/tasks.ts";
import { ago, lampOf, since } from "../fleet/line.ts";
import { FilesSection } from "../task-files/FilesSection.tsx";
import type { TaskCommands } from "./commands.ts";
import { useFocusKept } from "./focus-kept.ts";
import { CancelTask, OpenAgain } from "./TaskActs.tsx";
import "./tasks.css";

type Chip = { tone: Tone; label: string };

/** Where an open task stands, in the Tasks screen's words. */
const STANDS: Readonly<Record<TaskStands, Chip>> = {
  held: { tone: "accent", label: "In progress" },
  available: { tone: "neutral", label: "Available" },
  put_off: { tone: "neutral", label: "Backlog" },
};

const ENDS: Readonly<Record<Exclude<SubtaskRow["state"], "open">, Chip>> = {
  done: { tone: "positive", label: "Done" },
  cancelled: { tone: "neutral", label: "Cancelled" },
};

/** What a task's chip says; none for an open one that doesn't say where it stands. */
function chipOf({ state, stands }: Pick<SubtaskRow, "state" | "stands">): Chip | null {
  if (state !== "open") return ENDS[state];
  return stands === null ? null : STANDS[stands];
}

/** Why an agent is no longer on a task. */
const LEFT: Readonly<Record<AssignmentEndReason, string>> = {
  unassigned: "taken off",
  completed: "finished its part",
  task_finished: "on it to the end",
  agent_closed: "closed",
  parent_ended: "ended with its parent",
};

/** What the page says of an agent on the task: the fleet view's row. */
export type TaskPageAgent = Pick<
  AgentListRow,
  "id" | "label" | "state" | "startPhase" | "activity" | "needsYou" | "headline" | "labels"
>;

/** The fleet's agents by id, or undefined while they can't be read. */
type Agents = ReadonlyMap<string, TaskPageAgent> | undefined;

/** A task whose own row this build could read. */
export type ReadTask = TaskInFull & { readonly card: NonNullable<TaskInFull["card"]> };

export type TaskPageProps = {
  task: ReadTask;
  /** The fleet's agents, which name those on the task; left out while they can't be read. */
  agents?: readonly TaskPageAgent[] | undefined;
  /** The files in its folder; left out where they aren't read. */
  files?: Read<FolderFiles>;
  /** The clock the page's ages are counted to. */
  now: number;
  /** What the person can do to it; left out while the page can't tell where it stands. */
  commands?: TaskCommands | undefined;
  /** Drawn above the task: what went wrong. */
  children?: ReactNode;
};

/** One task: how it ended, its brief, who is on it, its subtasks, its files and its notes. */
export function TaskPage({ task, agents, files, now, commands, children }: TaskPageProps) {
  const id = useId();
  const { card, holders, holderCount, past, pastCount } = task;
  const { links, subtasks, subtaskCount, notes, noteCount } = task;
  const byId = agents && new Map(agents.map((agent) => [agent.id, agent]));
  const open = card.state === "open";
  const chip = chipOf(card);
  const focus = useFocusKept();
  return (
    <article className="task-page" aria-labelledby={id} {...focus}>
      <header className="task-board-head">
        <RouteLink to={{ name: "tasks" }} className="task-link">
          Tasks
        </RouteLink>
        <h1 id={id}>
          {card.shortId !== null && (
            <>
              <span className="task-id">{card.shortId}</span>{" "}
            </>
          )}
          {card.title}
        </h1>
        {open && chip && <StatusChip {...chip} />}
        {!open && commands && <OpenAgain commands={commands} />}
        {open && commands && <CancelTask task={task} commands={commands} />}
      </header>
      <ScrollPane label="The task in full">
        <div className="task-board-body">
          {children}
          {!open && <Result task={task} agents={byId} now={now} />}
          <Facts card={card} agents={byId} now={now} />
          <Section title={askedFor(card)}>
            <p className="task-text">{card.brief}</p>
            {card.briefCut && <Cut what="brief" />}
          </Section>
          {links.length > 0 && (
            <Section title="Links">
              <Rows rows={links} count={null} cut={["first", "links"]}>
                {(row) => <OutsideLink row={row} now={now} />}
              </Rows>
            </Section>
          )}
          {open && (
            <Section title="Agents">
              <Rows
                rows={holders}
                count={holderCount}
                cut={["first", "agents on it"]}
                empty="No one is on it."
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
          {files && (
            <FilesSection taskId={card.shortId ?? card.id} read={files} saysNone={open} now={now} />
          )}
          {(open || notes.length > 0 || (noteCount ?? 0) > 0) && (
            <Section title="Notes">
              <Rows rows={notes} count={noteCount} cut={["newest", "notes"]} empty="No notes yet.">
                {(row) => <Note row={row} agents={byId} now={now} />}
              </Rows>
            </Section>
          )}
        </div>
      </ScrollPane>
    </article>
  );
}

/** What a task's brief is called: the person's own words, or an agent's. */
const askedFor = ({ ownerAgentId }: ReadTask["card"]) =>
  ownerAgentId === null ? "What you asked for" : "What was asked for";

/**
 * How an ended task ended: who came off it last, if by its end, when, its note, and who was on it
 * before. The rows don't say when each ended, so no more are told apart from an earlier end's.
 */
function Result({ task, agents, now }: { task: ReadTask; agents: Agents; now: number }) {
  const { card, past, pastCount } = task;
  const last = past[0]?.endReason === "task_finished" ? past[0] : undefined;
  const before = last === undefined ? past : past.slice(1);
  const chip = chipOf(card);
  const count = pastCount === null || last === undefined ? pastCount : pastCount - 1;
  return (
    <section className="task-result" aria-label="How it ended">
      <p className="task-result-head">
        {chip && <StatusChip {...chip} />}
        <span>
          {last !== undefined && (
            <>
              <AgentLink id={last.agentId} agents={agents} />
              {", "}
            </>
          )}
          {card.finishedAt !== null && ago(card.finishedAt, now)}
        </span>
      </p>
      {card.note !== null && <p className="task-text">{card.note}</p>}
      {card.noteCut && <Cut what="note" />}
      {before.length > 0 && <Past past={before} count={count} agents={agents} />}
    </section>
  );
}

/** Whose it is, what it is part of, and when it was made. */
function Facts({ card, agents, now }: { card: ReadTask["card"]; agents: Agents; now: number }) {
  const { ownerAgentId, parentTaskId, parentShortId, createdAt } = card;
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
          <RouteLink to={taskRoute(parentTaskId, parentShortId)} className="task-link">
            {parentShortId ?? "its parent task"}
          </RouteLink>
        </li>
      )}
      <li>{`Made ${ago(createdAt, now)}`}</li>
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

/**
 * An address outside Bazhen: the row opens it in a new tab. One the person's script no longer
 * answers for says when it last did, as what it shows may be old.
 */
function OutsideLink({ row, now }: { row: TaskLinkRow; now: number }) {
  const { address, name, labels, notReadSince } = row;
  const read = notReadSince === null ? null : `Last read ${ago(notReadSince, now)}`;
  const says = [read, name === null ? null : address].filter((part) => part !== null);
  return (
    <div className="task-row">
      <a href={address} target="_blank" rel="noopener noreferrer" className="task-row-title">
        {name ?? address}
      </a>
      <span className="task-row-under">
        {labels.map(({ text, tone }, i) => (
          <StatusChip key={i} tone={tone} label={text} />
        ))}
        {says.length > 0 && <span className="task-row-says">{says.join(" · ")}</span>}
      </span>
    </div>
  );
}

/** An agent on the task: the row opens it. */
function Holder({ row, agents }: { row: TaskHolderRow; agents: Agents }) {
  const agent = agents?.get(row.agentId);
  const label = agent?.label ?? (agents === undefined ? "An agent" : "An agent that isn't listed");
  const state = agent && lampOf(agent);
  return (
    <div className="task-row">
      <RouteLink
        to={{ name: "agent", id: row.agentId }}
        className="task-row-title"
        label={[saidAgent(label), row.role, state?.word]
          .filter((part) => part !== undefined)
          .join(", ")}
      >
        {label}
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
  const chip = chipOf(row);
  return (
    <div className="task-row">
      {row.shortId !== null && <span className="task-row-id">{row.shortId}</span>}
      <RouteLink
        to={taskRoute(row.id, row.shortId)}
        className="task-row-title"
        label={[taskName(row), chip?.label.toLowerCase() ?? []].flat().join(", ")}
      >
        {row.title}
      </RouteLink>
      {chip && <StatusChip {...chip} />}
    </div>
  );
}

function Note({ row, agents, now }: { row: TaskNoteRow; agents: Agents; now: number }) {
  const { agentId, role, text, textCut, at } = row;
  return (
    <div className="task-note">
      <p className="task-note-head">
        {agentId === null ? "You" : <AgentLink id={agentId} agents={agents} />}
        {role !== null && <span>{role}</span>}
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
      <AgentLabel label={labelOf(id, agents)} />
    </RouteLink>
  );
}

/** An agent by name, or what can be said of one the fleet doesn't list, or that isn't read. */
function labelOf(id: string, agents: Agents): string {
  if (agents === undefined) return "an agent";
  return agents.get(id)?.label ?? "an agent that isn't listed";
}
