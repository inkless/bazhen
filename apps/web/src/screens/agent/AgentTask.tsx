import { ErrorState } from "@bazhen/web-ui/ErrorState.tsx";
import { Skeleton } from "@bazhen/web-ui/Skeleton.tsx";
import { StatusChip } from "@bazhen/web-ui/StatusChip.tsx";
import { type ReactNode, useId } from "react";
import { RouteLink } from "../../shell/router.tsx";
import type { Route, RouteOf } from "../../shell/routes.ts";
import type { SizeClass } from "../../shell/Shell.tsx";
import { useAgentNames } from "../../subjects/agent-names.ts";
import { type HeldTask, useFleet } from "../../subjects/fleet.ts";
import { useTask } from "../../subjects/task.ts";
import { type FolderFiles, isDrawable, type Read, useFolder } from "../../subjects/task-files.ts";
import { taskName } from "../../subjects/tasks.ts";
import { useTogether } from "../live.ts";
import { PageSection } from "../tasks/PageSection.tsx";
import type { ReadTask } from "../tasks/TaskPage.tsx";
import {
  AgentLink,
  Brief,
  Note,
  NoteText,
  OutsideLink,
  Result,
  ResultText,
  Subtask,
} from "../tasks/TaskSections.tsx";
import { type Known, agentOf, agentsIn } from "../tasks/known.ts";
import { chipOf } from "../tasks/stands.tsx";
import { Texts } from "../tasks/Texts.tsx";
import { LOADING, MOST_MS } from "./agent.ts";
import { FilesInPlace, type ShownFolder } from "./FilesInPlace.tsx";
import { LatestFiles } from "./LatestFiles.tsx";
import { Peek, useCuts } from "./Peek.tsx";
import "../tasks/tasks.css";
import "../tasks/task-page.css";
import "./agent-task.css";

/** The task's page, or its files there. */
type AtTask = RouteOf<"task">;

/** The most of each that Details lists: the rest is on the task's page. */
const MOST = { links: 5, subtasks: 5, notes: 2 };

export type AgentTaskProps = {
  agentId: string;
  held: HeldTask;
  /** Whether the agent is on it still, not only the last to have finished its part. */
  isOn: boolean;
  /** The window's. */
  size: SizeClass;
  now: number;
  /** The agent's own folder, whose files open in Details' place too. */
  own?: ShownFolder;
  /** Whether it comes into Details that are drawn already, and so may not take them away. */
  isAdded?: boolean;
  /** What Details has under the task. */
  children?: ReactNode;
};

/**
 * The start of each part of an agent's task, over the rest of Details. A file of it opens in
 * Details' place, so the terminal beside it stays; all else is on the task's page.
 */
export function AgentTask({
  agentId,
  held,
  isOn,
  size,
  now,
  own,
  isAdded = false,
  children,
}: AgentTaskProps) {
  const { taskId, shortId, title } = held;
  const live = useTask(taskId);
  const { files, readAgain } = useFolder({ of: "task", id: taskId });
  const fleet = useFleet();
  const isRead =
    live.status !== "loading" && isDrawable(files) && (own === undefined || isDrawable(own.files));
  const isDrawn = useTogether(isRead || isAdded, MOST_MS);
  if (!isDrawn) return <Skeleton label={LOADING} />;
  const id = shortId ?? taskId;
  const problem = live.status === "error" ? live.error : null;
  const data = live.status === "loading" ? undefined : live.data;
  const task = data?.card ? { ...data, card: data.card } : undefined;
  const listed =
    fleet.status === "loading"
      ? undefined
      : fleet.data && new Map(fleet.data.agents.map((agent) => [agent.id, agent]));
  const folder = {
    folder: { of: "task", id },
    name: taskName({ shortId, title }),
    files,
    readAgain,
  } as const;
  return (
    <FilesInPlace
      agentId={agentId}
      folders={own === undefined ? [folder] : [folder, own]}
      size={size}
      now={now}
    >
      <TaskInShort
        held={{ shortId, title }}
        to={{ name: "task", id }}
        task={task}
        files={files}
        readAgain={readAgain}
        fleet={listed}
        isOn={isOn}
        now={now}
      >
        {live.status === "loading" && <Skeleton label="Loading the task" />}
        {live.status !== "loading" && (problem !== null || task === undefined) && (
          <ErrorState
            message={`Couldn't read the task: ${problem?.message ?? "this page is older than the daemon"}`}
          />
        )}
      </TaskInShort>
      {children}
    </FilesInPlace>
  );
}

type InShortProps = {
  held: Pick<HeldTask, "shortId" | "title">;
  /** The task's page. */
  to: AtTask;
  /** Left out while it can't be read. */
  task: ReadTask | undefined;
  files: Read<FolderFiles>;
  readAgain: () => void;
  fleet: Known["fleet"];
  isOn: boolean;
  now: number;
  /** Drawn under the title: what goes on, or went wrong, as it is read. */
  children: ReactNode;
};

type PartsProps = Omit<InShortProps, "held" | "task"> & { task: ReadTask };

function TaskInShort({
  held,
  to,
  task,
  files,
  readAgain,
  fleet,
  isOn,
  now,
  children,
}: InShortProps) {
  const id = useId();
  const { shortId, title } = task?.card ?? held;
  const chip = task && chipOf(task.card);
  const header = (
    <header className="agent-task-title">
      <div>
        {shortId !== null && (
          <span className="task-id" aria-hidden="true">
            {shortId}
          </span>
        )}
        {chip && <StatusChip {...chip} />}
        <RouteLink to={to} className="task-link">
          Open the task
        </RouteLink>
      </div>
      <h3 id={id}>
        {shortId !== null && <span className="visually-hidden">{`${shortId} `}</span>}
        {title}
      </h3>
    </header>
  );
  return (
    <section className="agent-task" aria-labelledby={id}>
      {task === undefined ? (
        <>
          {header}
          {children}
        </>
      ) : (
        <Parts
          task={task}
          to={to}
          files={files}
          readAgain={readAgain}
          fleet={fleet}
          isOn={isOn}
          now={now}
        >
          {header}
          {children}
        </Parts>
      )}
    </section>
  );
}

/** What the task has, once it is read, around `children`. */
function Parts({ task, to, files, readAgain, fleet, isOn, now, children }: PartsProps) {
  const live = useAgentNames(agentsIn(task));
  const agents = { fleet, names: live.status === "loading" ? undefined : live.data };
  return (
    <Texts task={task} files={files} under={4}>
      <Links task={task} to={to} now={now} />
      {children}
      {task.card.state !== "open" && <Ended task={task} to={to} agents={agents} now={now} />}
      {task.card.state === "open" && !isOn && <PartDone task={task} agents={agents} />}
      <Asked task={task} to={to} />
      <Subtasks task={task} to={to} />
      <LatestFiles
        title="Files"
        level={4}
        folder={{ of: "task", id: to.id }}
        read={files}
        readAgain={readAgain}
        now={now}
      />
      <Notes task={task} to={to} agents={agents} now={now} />
    </Texts>
  );
}

const More = ({ to, children }: { to: Route; children: string }) => (
  <RouteLink to={to} className="task-link">
    {children}
  </RouteLink>
);

/** Said where the task goes on without the agent: who is on it now. */
function PartDone({ task, agents }: { task: ReadTask; agents: Known }) {
  const [first] = task.holders;
  const others = (task.holderCount ?? task.holders.length) - 1;
  return (
    <p className="task-result">
      <span>
        This agent's part is finished.{" "}
        {first === undefined ? (
          "No one is on it now."
        ) : (
          <>
            {agentOf(first.agentId, agents) ? (
              <AgentLink id={first.agentId} agents={agents} />
            ) : (
              "Another agent"
            )}
            {others > 0 ? ` and ${others} more are on it now.` : " is on it now."}
          </>
        )}
      </span>
    </p>
  );
}

type PartProps = { task: ReadTask; to: AtTask };

function Ended({ task, to, agents, now }: PartProps & { agents: Known; now: number }) {
  const { isCut, onCut } = useCuts();
  const text = task.card.note !== null && (
    <>
      <Peek lines={3} name="result" onCut={onCut}>
        <ResultText card={task.card} />
      </Peek>
      {isCut && <More to={to}>Show all</More>}
    </>
  );
  return <Result task={task} agents={agents} now={now} text={text} />;
}

function Asked({ task: { card }, to }: PartProps) {
  const { isCut, onCut } = useCuts();
  const more = isCut && <More to={to}>Show all</More>;
  return (
    <PageSection title="What was asked for" more={more} level={4}>
      <Peek lines={3} name="brief" onCut={onCut}>
        <Brief card={card} />
      </Peek>
    </PageSection>
  );
}

/** The last added or changed. */
function Links({ task: { links, linkCount }, to, now }: PartProps & { now: number }) {
  if (links.length === 0) return null;
  const count = linkCount ?? links.length;
  return (
    <section aria-label="Links">
      <ul className="task-rows">
        {links.slice(0, MOST.links).map((row) => (
          <li key={row.id}>
            <OutsideLink row={row} now={now} folds />
          </li>
        ))}
      </ul>
      {count > MOST.links && <More to={to}>{`All ${count} links`}</More>}
    </section>
  );
}

/** Those still open first, and each of the two in the order they were made. */
function Subtasks({ task: { subtasks, subtaskCount }, to }: PartProps) {
  if (subtasks.length === 0) return null;
  const count = subtaskCount ?? subtasks.length;
  const open = subtasks.filter(({ state }) => state === "open");
  const ended = subtasks.filter(({ state }) => state !== "open");
  const done = ended.filter(({ state }) => state === "done").length;
  return (
    <PageSection
      title="Subtasks"
      count={count > subtasks.length ? undefined : `${done} of ${count} done`}
      more={count > MOST.subtasks && <More to={to}>{`All ${count} subtasks`}</More>}
      level={4}
    >
      <ul className="task-rows">
        {[...open, ...ended].slice(0, MOST.subtasks).map((row) => (
          <li key={row.id}>
            <Subtask row={row} />
          </li>
        ))}
      </ul>
    </PageSection>
  );
}

/** The newest. */
function Notes({ task, to, agents, now }: PartProps & { agents: Known; now: number }) {
  const { isCut, onCut } = useCuts();
  const { notes, noteCount } = task;
  if (notes.length === 0) return null;
  const count = noteCount ?? notes.length;
  const areMore = count > MOST.notes;
  return (
    <PageSection
      title="Notes"
      count={areMore ? undefined : count}
      more={
        (areMore || isCut) && <More to={to}>{areMore ? `All ${count} notes` : "Show all"}</More>
      }
      level={4}
    >
      <ul className="task-notes">
        {notes.slice(0, MOST.notes).map((row) => (
          <li key={row.id}>
            <Note row={row} agents={agents} now={now}>
              <Peek lines={2} name={row.id} onCut={onCut}>
                <NoteText row={row} />
              </Peek>
            </Note>
          </li>
        ))}
      </ul>
    </PageSection>
  );
}
