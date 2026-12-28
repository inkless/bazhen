import type { AgentListRow } from "@bazhen/protocol/web";
import { IconButton } from "@bazhen/web-ui/Button.tsx";
import { StatusChip } from "@bazhen/web-ui/StatusChip.tsx";
import { type ReactNode, useId } from "react";
import { useHost } from "../../host/hooks.ts";
import { RouteLink } from "../../shell/router.tsx";
import { taskRoute } from "../../shell/routes.ts";
import { ScrollPane } from "../../shell/ScrollPane.tsx";
import type { SizeClass } from "../../shell/Shell.tsx";
import { useToast } from "../../shell/toasts.tsx";
import { WayBack } from "../../shell/WayBack.tsx";
import type { AgentNames } from "../../subjects/agent-names.ts";
import type { TaskInFull } from "../../subjects/task.ts";
import type { FolderFiles, Read } from "../../subjects/task-files.ts";
import { FilesSection } from "../task-files/FilesSection.tsx";
import type { TaskCommands } from "./commands.ts";
import { useFocusKept } from "./focus-kept.ts";
import { TaskActs } from "./TaskActs.tsx";
import {
  About,
  AboutLine,
  Agents,
  Asked,
  Links,
  Notes,
  Result,
  Subtasks,
} from "./TaskSections.tsx";
import { chipOf } from "./stands.tsx";
import { Texts } from "./Texts.tsx";
import "./tasks.css";
import "./task-page.css";

/** What the page says of an agent on the task: the fleet view's row. */
export type TaskPageAgent = Pick<
  AgentListRow,
  | "id"
  | "label"
  | "state"
  | "startPhase"
  | "activity"
  | "needsYou"
  | "headline"
  | "labels"
  | "remote"
>;

/** A task whose own row this build could read. */
export type ReadTask = TaskInFull & { readonly card: NonNullable<TaskInFull["card"]> };

export type TaskPageProps = {
  task: ReadTask;
  /** The part of it to go to once that is drawn. */
  at?: "files" | undefined;
  /** The window's: a large one has room for the facts beside the text. */
  size: SizeClass;
  /** The fleet's agents, which say what those on the task do; left out while they can't be read. */
  agents?: readonly TaskPageAgent[] | undefined;
  /** What the agents it names are called, those that have ended among them; left out while unread. */
  names?: AgentNames | undefined;
  /** The files in its folder; left out where they aren't read. */
  files?: Read<FolderFiles>;
  /** The clock the page's ages are counted to. */
  now: number;
  /** What the person can do to it; left out while the page can't tell where it stands. */
  commands?: TaskCommands | undefined;
  /** Drawn above the task: what went wrong. */
  children?: ReactNode;
};

/** A dialog that goes with focus in it was opened from the page's menu, which has it back. */
const menuOf = (page: HTMLElement, gone: Element) =>
  gone.closest("[role=dialog], [role=alertdialog]") &&
  page.querySelector<HTMLElement>(".task-page-bar > .button");

/**
 * One task. A large window has its text in the middle and what is around it in a column beside
 * that, each scrolling by itself; any other has all of it in one column. The sections are the same,
 * put in the page in the order they are seen, so that is the order they are read and tabbed in.
 */
export function TaskPage({
  task,
  at,
  size,
  agents,
  names,
  files,
  now,
  commands,
  children,
}: TaskPageProps) {
  const id = useId();
  const { card } = task;
  const fleet = agents && new Map(agents.map((agent) => [agent.id, agent]));
  const focus = useFocusKept(menuOf);
  const shown = { task, agents: { fleet, names }, now };
  const title = <Title card={card} id={id} />;
  const result = card.state !== "open" && <Result {...shown} />;
  const links = <Links {...shown} />;
  const on = <Agents {...shown} />;
  const asked = <Asked card={card} />;
  const notes = <Notes {...shown} />;
  const subtasks = <Subtasks task={task} />;
  const folder = files && <FilesSection read={files} now={now} isSought={at === "files"} />;
  return (
    <article className="task-page" aria-labelledby={id} {...focus}>
      <Bar card={card}>{commands && <TaskActs task={task} commands={commands} />}</Bar>
      <Texts task={task} files={files}>
        {size === "large" ? (
          <div className="task-page-room">
            <ScrollPane label="The task">
              <div className="task-page-column">
                {children}
                {title}
                {result}
                {links}
                {asked}
                {notes}
              </div>
            </ScrollPane>
            <ScrollPane label="About the task">
              <div className="task-page-side">
                <About task={task} now={now} />
                {on}
                {subtasks}
                {folder}
              </div>
            </ScrollPane>
          </div>
        ) : (
          <ScrollPane label="The task">
            <div className="task-page-column">
              {children}
              <div className="task-page-top">
                {title}
                <AboutLine task={task} now={now} />
              </div>
              {result}
              {links}
              {on}
              {asked}
              {notes}
              {subtasks}
              {folder}
            </div>
          </ScrollPane>
        )}
      </Texts>
    </article>
  );
}

/** The way back to the tasks and up to its parent, and what is rarely done. */
function Bar({ card, children }: { card: ReadTask["card"]; children: ReactNode }) {
  const { parentTaskId, parentShortId, parentTitle } = card;
  return (
    <div className="task-page-bar">
      <WayBack to={{ name: "tasks" }}>Tasks</WayBack>
      {parentTaskId !== null && (
        <p className="task-page-parent">
          <span aria-hidden="true">/</span>
          <span className="visually-hidden">Part of </span>
          <RouteLink to={taskRoute(parentTaskId, parentShortId)} className="task-link">
            {parentShortId ?? parentTitle ?? "its parent task"}
          </RouteLink>
          {parentShortId !== null && ` ${parentTitle ?? ""}`}
        </p>
      )}
      {children}
    </div>
  );
}

/** The heading is read with the id, which is drawn above it. */
function Title({ card, id }: { card: ReadTask["card"]; id: string }) {
  const { shortId, title } = card;
  const chip = chipOf(card);
  return (
    <header className="task-page-title">
      {(shortId !== null || chip !== null) && (
        <div className="task-page-kicker">
          {shortId !== null && <CopiedId shortId={shortId} />}
          {chip && <StatusChip {...chip} />}
        </div>
      )}
      <h1 id={id}>
        {shortId !== null && <span className="visually-hidden">{`${shortId} `}</span>}
        {title}
      </h1>
    </header>
  );
}

/** A task's short id, which one click selects, and a button that copies it where the page can. */
function CopiedId({ shortId }: { shortId: string }) {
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
      {host.capabilities.has("copy") && (
        <IconButton icon="copy" aria-label={`Copy ${shortId}`} onPress={() => void copy()} />
      )}
    </span>
  );
}
