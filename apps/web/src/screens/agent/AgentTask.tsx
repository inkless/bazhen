import { EmptyState } from "@bazhen/web-ui/EmptyState.tsx";
import { ErrorState } from "@bazhen/web-ui/ErrorState.tsx";
import { Skeleton } from "@bazhen/web-ui/Skeleton.tsx";
import { StatusChip } from "@bazhen/web-ui/StatusChip.tsx";
import { type ReactNode, useCallback, useId, useLayoutEffect, useRef, useState } from "react";
import { LinksTaken, RouteLink } from "../../shell/router.tsx";
import type { Route, RouteOf } from "../../shell/routes.ts";
import { scrollPaneIn } from "../../shell/ScrollPane.tsx";
import { type HeldTask, useFleet } from "../../subjects/fleet.ts";
import { useTask } from "../../subjects/task.ts";
import { type FolderFiles, type Read, useTaskFiles } from "../../subjects/task-files.ts";
import { taskName } from "../../subjects/tasks.ts";
import { FileOf, type MissingFile } from "../task-files/FileOf.tsx";
import { FileRow } from "../task-files/FilesSection.tsx";
import { PageSection } from "../tasks/PageSection.tsx";
import type { ReadTask } from "../tasks/TaskPage.tsx";
import {
  AgentLink,
  Brief,
  type ById,
  Note,
  NoteText,
  OutsideLink,
  Result,
  ResultText,
  Subtask,
} from "../tasks/TaskSections.tsx";
import { chipOf } from "../tasks/stands.tsx";
import { Texts } from "../tasks/Texts.tsx";
import { Peek, useCuts } from "./Peek.tsx";
import "../tasks/tasks.css";
import "../tasks/task-page.css";
import "./agent-task.css";

/** The task's page, or its files there. */
type AtTask = RouteOf<"task">;

/** The most of each that Details lists: the rest is on the task's page. */
const MOST = { links: 3, subtasks: 5, files: 3, notes: 2 };

export type AgentTaskProps = {
  held: HeldTask;
  /** Whether the agent is on it still, not only the last to have finished its part. */
  isOn: boolean;
  now: number;
  /** What Details has under the task. */
  children?: ReactNode;
};

/**
 * The start of each part of an agent's task, over the rest of Details. A file of it opens in
 * Details' place, so the terminal beside it stays; all else is on the task's page.
 */
export function AgentTask({ held, isOn, now, children }: AgentTaskProps) {
  const { taskId, shortId, title } = held;
  const live = useTask(taskId);
  const files = useTaskFiles(taskId);
  const fleet = useFleet();
  const id = shortId ?? taskId;
  const { path, box, take } = useFileInPlace(id);
  const problem = live.status === "error" ? live.error : null;
  const data = live.status === "loading" ? undefined : live.data;
  const task = data?.card ? { ...data, card: data.card } : undefined;
  const agents =
    fleet.status === "loading"
      ? undefined
      : fleet.data && new Map(fleet.data.agents.map((agent) => [agent.id, agent]));
  return (
    <div ref={box} className="agent-with-task">
      <LinksTaken value={take}>
        {path !== null && (
          <div className="agent-file">
            <FileOf
              task={{ id, name: taskName({ shortId, title }) }}
              files={files}
              path={path}
              now={now}
              Missing={NoFile}
              aside={
                <LinksTaken value={NONE_TAKEN}>
                  <RouteLink to={{ name: "task-file", id, path }} className="task-link">
                    Open large
                  </RouteLink>
                </LinksTaken>
              }
            />
          </div>
        )}
        <div hidden={path !== null}>
          <TaskInShort
            held={{ shortId, title }}
            to={{ name: "task", id }}
            task={task}
            files={files}
            agents={agents}
            isOn={isOn}
            now={now}
          >
            {live.status === "loading" && <Skeleton label="Loading the task" />}
            {live.status !== "loading" && (problem !== null || task === undefined) && (
              <ErrorState
                message={`Can't read the task: ${problem?.message ?? "this page is older than the daemon"}`}
              />
            )}
          </TaskInShort>
          {children}
        </div>
      </LinksTaken>
    </div>
  );
}

const NONE_TAKEN = () => false;

const NoFile = ({ title, id }: MissingFile) => (
  <EmptyState title={title}>
    <RouteLink to={{ name: "task", id }}>Back to the task</RouteLink>
  </EmptyState>
);

/**
 * The file of task `id` that is open in Details' place, and what takes a link to one, or from it
 * back to the task. Focus goes to the file as it opens, and back to what opened it.
 */
function useFileInPlace(id: string) {
  const [path, setPath] = useState<string | null>(null);
  const box = useRef<HTMLDivElement>(null);
  const opener = useRef<Element | null>(null);
  const drawn = useRef<string | null>(null);
  const take = useCallback(
    (to: Route) => {
      if (!("id" in to) || to.id !== id) return false;
      if (to.name === "task-file") {
        if (path === null) opener.current = document.activeElement;
        setPath(to.path);
        return true;
      }
      if (to.name !== "task" || path === null) return false;
      setPath(null);
      return true;
    },
    [id, path],
  );
  useLayoutEffect(() => {
    if (drawn.current === path || box.current === null) return;
    drawn.current = path;
    const opened = opener.current;
    const back = opened instanceof HTMLElement && opened.isConnected ? opened : null;
    const to = path === null ? (back ?? box.current.querySelector("a")) : scrollPaneIn(box.current);
    to?.focus();
  }, [path]);
  return { path, box, take };
}

type InShortProps = {
  held: Pick<HeldTask, "shortId" | "title">;
  /** The task's page. */
  to: AtTask;
  /** Left out while it can't be read. */
  task: ReadTask | undefined;
  files: Read<FolderFiles>;
  agents: ById;
  isOn: boolean;
  now: number;
  /** Drawn under the title: what goes on, or went wrong, as it is read. */
  children: ReactNode;
};

function TaskInShort({ held, to, task, files, agents, isOn, now, children }: InShortProps) {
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
        <Texts task={task} files={files} under={4}>
          <Links task={task} to={to} now={now} />
          {header}
          {children}
          {task.card.state !== "open" && <Ended task={task} to={to} agents={agents} now={now} />}
          {task.card.state === "open" && !isOn && <PartDone task={task} agents={agents} />}
          <Asked task={task} to={to} />
          <Subtasks task={task} to={to} />
          <Files read={files} to={to} now={now} />
          <Notes task={task} to={to} agents={agents} now={now} />
        </Texts>
      )}
    </section>
  );
}

const More = ({ to, children }: { to: Route; children: string }) => (
  <RouteLink to={to} className="task-link">
    {children}
  </RouteLink>
);

/** Said where the task goes on without the agent: who is on it now. */
function PartDone({ task, agents }: { task: ReadTask; agents: ById }) {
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
            {agents?.has(first.agentId) ? (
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

function Ended({ task, to, agents, now }: PartProps & { agents: ById; now: number }) {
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

function Links({ task: { links }, to, now }: PartProps & { now: number }) {
  if (links.length === 0) return null;
  return (
    <section aria-label="Links">
      <ul className="task-rows">
        {links.slice(0, MOST.links).map((row) => (
          <li key={row.id}>
            <OutsideLink row={row} now={now} />
          </li>
        ))}
      </ul>
      {links.length > MOST.links && <More to={to}>{`All ${links.length} links`}</More>}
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

/** Those written to last, the newest first. */
function Files({ read, to, now }: { read: Read<FolderFiles>; to: AtTask; now: number }) {
  if (read.status === "reading") return null;
  const { files = [], more = false } = read.data ?? {};
  if (read.status === "ready" && files.length === 0) return null;
  const isCut = more || files.length > MOST.files;
  const latest = files.toSorted((a, b) => Date.parse(b.modifiedAt) - Date.parse(a.modifiedAt));
  return (
    <PageSection
      title="Files"
      count={isCut || files.length === 0 ? undefined : files.length}
      more={
        isCut && (
          <More to={{ ...to, at: "files" }}>
            {more ? "All files" : `All ${files.length} files`}
          </More>
        )
      }
      level={4}
    >
      {read.status === "failed" && <p>{`Can't list the task's files: ${read.message}`}</p>}
      {files.length > 0 && (
        <ul className="task-rows">
          {latest.slice(0, MOST.files).map((file) => (
            <li key={file.path}>
              <FileRow taskId={to.id} file={file} now={now} />
            </li>
          ))}
        </ul>
      )}
    </PageSection>
  );
}

/** The newest. */
function Notes({ task, to, agents, now }: PartProps & { agents: ById; now: number }) {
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
