import type { AssignmentEndReason } from "@bazhen/protocol/web";
import { Icon } from "@bazhen/web-ui/Icon.tsx";
import { Lamp } from "@bazhen/web-ui/Lamp.tsx";
import { StatusChip } from "@bazhen/web-ui/StatusChip.tsx";
import { LAMP_TONES } from "@bazhen/web-ui/tone.ts";
import { Button, IconButton } from "@bazhen/web-ui/Button.tsx";
import { type ReactNode, useLayoutEffect, useRef, useState } from "react";
import { useHost } from "../../host/hooks.ts";
import { RouteLink } from "../../shell/router.tsx";
import { type RouteOf, taskRoute } from "../../shell/routes.ts";
import { useToast } from "../../shell/toasts.tsx";
import { AgentLabel, saidAgent } from "../../subjects/agent-name.tsx";
import type {
  SubtaskRow,
  TaskHolderRow,
  TaskLinkRow,
  TaskNoteRow,
  TaskPastRow,
  TaskWait,
} from "../../subjects/task.ts";
import { taskName } from "../../subjects/tasks.ts";
import { Peek, useCuts } from "../agent/Peek.tsx";
import { ago, ended, lampOf, since } from "../fleet/line.ts";
import { Fold } from "./Fold.tsx";
import { type Known, agentOf, endOf } from "./known.ts";
import { FoldedLabels } from "./LinkLabels.tsx";
import { PageSection, Rows } from "./PageSection.tsx";
import { STANDS, Word, chipOf } from "./stands.tsx";
import type { ReadTask } from "./TaskPage.tsx";
import { Text } from "./Texts.tsx";

export type Shown = {
  task: ReadTask;
  agents: Known;
  now: number;
  /** The task's page, where only the start of each part is shown and the rest is there. */
  to?: RouteOf<"task"> | undefined;
  /** The agent whose Details these are, which needs no naming there. */
  agentId?: string;
};

/** The most of each that is listed where the rest is on the task's page. */
const SHORT = { links: 5, subtasks: 5, notes: 2 };

/** How many subtasks the task's page lists before the person asks for all. */
const FIRST_SUBTASKS = 8;

const levelOf = (to: Shown["to"]) => (to === undefined ? 2 : 4);

/** The way to all `count` of a part's rows, where not all are shown. */
const wayToAll = (to: Shown["to"], count: number, what: keyof typeof SHORT) =>
  to !== undefined && count > SHORT[what] ? (
    <More to={to}>{`All ${count} ${what}`}</More>
  ) : undefined;

const More = ({ to, children }: { to: RouteOf<"task">; children: string }) => (
  <RouteLink to={to} className="task-link">
    {children}
  </RouteLink>
);

export type TitleProps = Pick<Shown, "to"> & {
  /** What it has of these before the task is read. */
  card: Pick<ReadTask["card"], "shortId" | "title"> & Partial<ReadTask["card"]>;
  /** The heading's. */
  id: string;
};

/** The heading is read with the id, which is drawn above it. */
export function Title({ card: { shortId, title, state, stands = null }, id, to }: TitleProps) {
  const chip = state && chipOf({ state, stands });
  const Heading = to ? "h3" : "h1";
  return (
    <header className="task-page-title">
      {(shortId !== null || chip || to) && (
        <div className="task-page-kicker">
          {shortId !== null && <CopiedId shortId={shortId} isCopied={to === undefined} />}
          {chip && <StatusChip {...chip} />}
          {to && <More to={to}>Open the task</More>}
        </div>
      )}
      <Heading id={id}>
        {shortId !== null && <span className="visually-hidden">{`${shortId} `}</span>}
        {title}
      </Heading>
    </header>
  );
}

/** A task's short id, which one click selects, and on its page a button that copies it where that can. */
function CopiedId({ shortId, isCopied }: { shortId: string; isCopied: boolean }) {
  const host = useHost();
  const { show } = useToast();
  const copy = () =>
    host.copy(shortId).then(
      () => show(`Copied ${shortId}.`),
      () =>
        show(`${shortId} wasn't copied.`, {
          failure: true,
          detail: "Click it to select it, and copy it from there.",
        }),
    );
  return (
    <span className="task-page-id">
      <span className="task-id" aria-hidden="true">
        {shortId}
      </span>
      {isCopied && host.capabilities.has("copy") && (
        <IconButton icon="copy" aria-label={`Copy ${shortId}`} onPress={() => void copy()} />
      )}
    </span>
  );
}

/** Why an agent is no longer on a task. */
const LEFT: Readonly<Record<AssignmentEndReason, string>> = {
  unassigned: "taken off",
  completed: "finished its part",
  task_finished: "on it to the end",
  agent_closed: "closed",
  parent_ended: "ended with its parent",
};

/** How an ended task ended: who finished or cancelled it, when, and the note it ended with. */
export function Result({ task, agents, now, to, agentId }: Shown) {
  const { isCut, onCut } = useCuts();
  const { card, holders, past } = task;
  const { finishedAt, note } = card;
  // The agent shown beside this needs no second naming.
  const isShown = (id: string) =>
    to ? id === agentId : [...holders, ...past].some((row) => row.agentId === id);
  const by = card.finishedBy?.agentId && isShown(card.finishedBy.agentId) ? null : card.finishedBy;
  const text = note !== null && (
    <>
      <Text>{note}</Text>
      {card.noteCut && <Cut what="note" />}
    </>
  );
  const how = card.state === "cancelled" ? "Cancelled" : "Finished";
  const end = by?.agentId ? endOf(by.agentId, agents) : null;
  const when = finishedAt === null ? "" : ` ${ago(finishedAt, now)}`.trimEnd();
  return (
    <section className="task-result" aria-label="How it ended">
      <p>
        {how}
        {when}
        {by !== null && (
          <> by {by.agentId === null ? "you" : <AgentLink id={by.agentId} agents={agents} />}</>
        )}
        {end !== null && `, ${end}`}
      </p>
      {text && to ? (
        <Peek lines={3} name="result" onCut={onCut}>
          {text}
        </Peek>
      ) : (
        text && <Fold key={card.id}>{text}</Fold>
      )}
      {to && isCut && <More to={to}>Show all</More>}
    </section>
  );
}

/** What the page says of the task beside its text: its project, its age, and what it waits for. */
export function About({ task, now }: Shown) {
  const { project, createdAt } = task.card;
  return (
    <dl className="task-facts" aria-label="About it">
      {project !== null && (
        <>
          <dt>Project</dt>
          <dd>{project}</dd>
        </>
      )}
      <dt>Made</dt>
      <dd>{ago(createdAt, now)}</dd>
      {isWaiting(task) && (
        <>
          <dt>Waits on</dt>
          <dd>
            <Waits task={task} />
          </dd>
        </>
      )}
    </dl>
  );
}

/** The same under the title, where there is no column beside the text; in Details only what it waits for. */
export function AboutLine({ task, now, to }: Shown) {
  const { project, createdAt } = task.card;
  const made = ago(createdAt, now);
  return (
    <>
      {to === undefined && (
        <p className="task-facts-line">
          {project === null ? `Made ${made}` : `${project} · made ${made}`}
        </p>
      )}
      {isWaiting(task) && (
        <div className="task-facts-line">
          Waits on <Waits task={task} />
        </div>
      )}
    </>
  );
}

/** An ended task waits for nothing, whatever it was told to wait for. */
const isWaiting = ({ card, waitsOn, waitsOnCount }: ReadTask) =>
  card.state === "open" && (waitsOn.length > 0 || (waitsOnCount ?? 0) > 0);

function Waits({ task: { waitsOn, waitsOnCount } }: { task: ReadTask }) {
  const more = (waitsOnCount ?? 0) - waitsOn.length;
  return (
    <ul className="task-waits">
      {waitsOn.map((row) => (
        <li key={row.id}>
          <WaitedFor row={row} />
        </li>
      ))}
      {more > 0 && <li>{waitsOn.length === 0 ? `${more} tasks` : `and ${more} more`}</li>}
    </ul>
  );
}

function WaitedFor({ row }: { row: TaskWait }) {
  const { id, shortId, title, stands } = row;
  return (
    <>
      <RouteLink to={taskRoute(id, shortId)} className="task-link">
        {shortId ?? title}
      </RouteLink>
      {shortId !== null && ` ${title}`} <Word {...STANDS[stands]} />
    </>
  );
}

/** The last added or changed first. */
export function Links({ task: { links, linkCount }, now, to }: Shown) {
  if (links.length === 0) return null;
  return (
    <section aria-label="Links">
      <Rows rows={links} count={linkCount} cut={["first", "links"]} most={to && SHORT.links}>
        {(row) => <OutsideLink row={row} now={now} folds={to !== undefined} />}
      </Rows>
      {wayToAll(to, linkCount ?? links.length, "links")}
    </section>
  );
}

/** A pull request's address, as the sites that host code write one. */
const PULL = /\/(?:pull|pulls|pull-requests|merge_requests)\/\d+/;

/**
 * An address outside Bazhen: the row opens it in a new tab. One the person's script no longer
 * answers for says when it last did, as what it shows may be old.
 */
function OutsideLink({
  row,
  now,
  folds,
}: {
  row: TaskLinkRow;
  now: number;
  /** Whether it shows but the first lines of its labels, and the rest at a press. */
  folds: boolean;
}) {
  const { address, name, labels, notReadSince } = row;
  const short = address.replace(/^https:\/\//, "");
  return (
    <div className="task-row task-outside">
      <Icon name={PULL.test(address) ? "git-pull-request" : "external-link"} size="md" />
      <div className="task-outside-says">
        <a href={address} target="_blank" rel="noopener noreferrer" className="task-row-title">
          {name ?? short}
        </a>
        {folds ? (
          <FoldedLabels labels={labels} name={name ?? short} />
        ) : (
          labels.map(({ text, tone }, i) => <StatusChip key={i} tone={tone} label={text} />)
        )}
        {notReadSince !== null && (
          <span className="task-outside-read">{`Last read ${ago(notReadSince, now)}`}</span>
        )}
        {name !== null && <span className="task-outside-address">{short}</span>}
      </div>
    </div>
  );
}

export function Asked({ task: { card }, to }: Shown) {
  const { isCut, onCut } = useCuts();
  const brief = (
    <>
      <Text>{card.brief}</Text>
      {card.briefCut && <Cut what="brief" />}
    </>
  );
  return (
    <PageSection
      title="What was asked for"
      more={to && isCut && <More to={to}>Show all</More>}
      level={levelOf(to)}
    >
      {to ? (
        <Peek lines={3} name="brief" onCut={onCut}>
          {brief}
        </Peek>
      ) : (
        <Fold key={card.id}>{brief}</Fold>
      )}
    </PageSection>
  );
}

/** The agent on it, or that was to its end, and under it who was before, in a line each. */
export function Agents({ task, agents, now }: Shown) {
  const { card, holders, holderCount, past, pastCount } = task;
  const isOpen = card.state === "open";
  if (!isOpen && past.length === 0) return null;
  const isLast = (row: TaskPastRow) => !isOpen && row.endReason === "task_finished";
  const on = isOpen ? holders : past.filter(isLast);
  const before = past.filter((row) => !isLast(row));
  const count = isOpen ? holderCount : on.length;
  return (
    <PageSection title={(count ?? on.length) > 1 ? "Agents" : "Agent"}>
      <Rows
        rows={on}
        count={count}
        cut={["first", "agents on it"]}
        empty={isOpen ? "No one is on it." : undefined}
      >
        {(row) => <OnIt row={row} agents={agents} now={now} />}
      </Rows>
      {before.length > 0 && (isOpen || on.length > 0) && <p>Before</p>}
      <Rows
        rows={before}
        count={pastCount === null ? null : pastCount - (past.length - before.length)}
        cut={["latest", "earlier agents"]}
      >
        {(row) => <Earlier row={row} agents={agents} />}
      </Rows>
    </PageSection>
  );
}

/** The agent on the task: its name, then what it does and for how long, and its preset. The row opens it. */
function OnIt({ row, agents, now }: { row: TaskHolderRow; agents: Known; now: number }) {
  const { agentId, preset } = row;
  const agent = agents.fleet?.get(agentId);
  const label = nameOf(agentId, agents);
  const state = agent && !ended(agent.state) ? lampOf(agent) : undefined;
  const age = state && agent ? since(agent.stateChangedAt, now) : "";
  const word = state?.word ?? endOf(agentId, agents);
  const does = state ? (
    <>
      <Word tone={LAMP_TONES[state.lamp]} label={state.word} />
      {age !== "" && age !== "now" && ` for ${age}`}
    </>
  ) : (
    word
  );
  return (
    <div className="task-row task-agent">
      {state && <Lamp state={state.lamp} />}
      <RouteLink
        to={{ name: "agent", id: agentId }}
        className="task-row-title"
        label={[saidAgent(label), preset, word].filter(Boolean).join(", ")}
      >
        {label}
      </RouteLink>
      {(does || preset) && (
        <span className="task-agent-says">
          {does}
          {does && preset && " · "}
          {preset}
        </span>
      )}
    </div>
  );
}

/** An agent that was on the task, why it no longer is, and whether it has ended since: the row opens it. */
function Earlier({ row, agents }: { row: TaskPastRow; agents: Known }) {
  const label = nameOf(row.agentId, agents);
  const left = row.endReason === null ? null : LEFT[row.endReason];
  const end = endOf(row.agentId, agents);
  const isSaid = row.endReason === "agent_closed" && end !== null;
  const says = [row.preset, isSaid ? null : left, end].filter(Boolean).join(", ");
  return (
    <div className="task-row task-line task-earlier">
      <RouteLink
        to={{ name: "agent", id: row.agentId }}
        className="task-row-title"
        label={[saidAgent(label), says].filter(Boolean).join(", ")}
      >
        {label}
      </RouteLink>
      {says !== "" && <span className="task-line-says">{says}</span>}
    </div>
  );
}

/** An agent by name at the start of its row, or what can be said of one that has none here. */
function nameOf(id: string, agents: Known): string {
  const agent = agentOf(id, agents);
  if (agent === null) return "An agent that isn't listed";
  return agent?.label ?? "An agent";
}

/** How far its subtasks are, those not shown among them; undefined where that can't be read. */
const doneOf = ({ subtaskCount, subtaskDoneCount }: ReadTask) =>
  subtaskCount === null || subtaskDoneCount === null
    ? undefined
    : `${subtaskDoneCount} of ${subtaskCount} done`;

/** The open ones first, as the daemon has them. */
export function Subtasks({ task, to }: Shown) {
  const { subtasks, subtaskCount } = task;
  const count = subtaskCount ?? subtasks.length;
  const list = useRef<HTMLUListElement>(null);
  const [areAll, setAll] = useState(false);
  useLayoutEffect(() => {
    // The button that had focus is gone.
    if (areAll) list.current?.querySelectorAll("a")[FIRST_SUBTASKS]?.focus({ preventScroll: true });
  }, [areAll]);
  if (count === 0) return null;
  const isLong = to === undefined && !areAll && subtasks.length > FIRST_SUBTASKS;
  return (
    <PageSection
      title="Subtasks"
      count={doneOf(task)}
      more={wayToAll(to, count, "subtasks")}
      level={levelOf(to)}
    >
      <Rows
        rows={subtasks}
        count={subtaskCount}
        cut={["first", "subtasks"]}
        most={to ? SHORT.subtasks : isLong ? FIRST_SUBTASKS : undefined}
        ref={list}
      >
        {(row) => <Subtask row={row} />}
      </Rows>
      {isLong && (
        <Button variant="link" onPress={() => setAll(true)}>
          {count > subtasks.length ? "Show more" : `Show all ${count}`}
        </Button>
      )}
    </PageSection>
  );
}

function Subtask({ row }: { row: SubtaskRow }) {
  const chip = chipOf(row);
  return (
    <div className="task-row task-line task-subtask">
      {row.shortId !== null && <span className="task-line-id">{row.shortId}</span>}
      <RouteLink
        to={taskRoute(row.id, row.shortId)}
        className="task-row-title"
        label={[taskName(row), chip?.label.toLowerCase() ?? []].flat().join(", ")}
      >
        {row.title}
      </RouteLink>
      {chip && <Word {...chip} />}
    </div>
  );
}

/** Its notes, the newest first. Only the page of an open task says that there are none. */
export function Notes({ task: { card, notes, noteCount }, agents, now, to }: Shown) {
  const { isCut, onCut } = useCuts();
  const count = noteCount ?? notes.length;
  if (count === 0 && (to || card.state !== "open")) return null;
  const all = wayToAll(to, count, "notes");
  return (
    <PageSection
      title="Notes"
      count={count === 0 || all ? undefined : count}
      more={all ?? (to && isCut && <More to={to}>Show all</More>)}
      level={levelOf(to)}
    >
      <Rows
        rows={notes}
        count={noteCount}
        cut={["newest", "notes"]}
        most={to && SHORT.notes}
        empty="No notes yet."
        plain
      >
        {(row) => {
          const text = (
            <>
              <Text>{row.text}</Text>
              {row.textCut && <Cut what="note" />}
            </>
          );
          return (
            <Note row={row} agents={agents} now={now}>
              {to ? (
                <Peek lines={2} name={row.id} onCut={onCut}>
                  {text}
                </Peek>
              ) : (
                text
              )}
            </Note>
          );
        }}
      </Rows>
    </PageSection>
  );
}

type NoteProps = { row: TaskNoteRow; agents: Known; now: number; children: ReactNode };

/** A note's age and who wrote it, over its text. */
function Note({ row, agents, now, children }: NoteProps) {
  const { agentId, preset, at } = row;
  const end = agentId === null ? null : endOf(agentId, agents);
  const says = [preset, end].filter(Boolean).join(", ");
  return (
    <div className="task-note">
      <span className="task-age">{since(at, now)}</span>
      <p className="task-note-who">
        <Author id={agentId} agents={agents} />
        {says !== "" && ` ${says}`}
      </p>
      {children}
    </div>
  );
}

/** Who wrote a note: the person, an agent, or one Bazhen has no agent for, which nothing leads to. */
function Author({ id, agents }: { id: string | null; agents: Known }) {
  if (id === null) return <b>You</b>;
  return agentOf(id, agents) === null ? (
    "Author not recorded"
  ) : (
    <AgentLink id={id} agents={agents} />
  );
}

/** Ends a text the daemon cut, as nothing else tells it from a whole one. */
const Cut = ({ what }: { what: "brief" | "note" }) => (
  <p className="task-cut" data-tone="caution">
    {`Cut here: the ${what} is longer than this page can show.`}
  </p>
);

export function AgentLink({ id, agents }: { id: string; agents: Known }) {
  return (
    <RouteLink to={{ name: "agent", id }} className="task-link">
      <AgentLabel label={labelOf(id, agents)} />
    </RouteLink>
  );
}

/** An agent by name, or what can be said of one that Bazhen has no agent for, or that isn't read. */
function labelOf(id: string, agents: Known): string {
  const agent = agentOf(id, agents);
  if (agent === null) return "an agent that isn't listed";
  return agent?.label ?? "an agent";
}
