import { SegmentedControl } from "@bazhen/web-ui/SegmentedControl.tsx";
import type { Tone } from "@bazhen/web-ui/tone.ts";
import { type ReactNode, useId, useMemo, useState } from "react";
import { ScrollPane } from "../../shell/ScrollPane.tsx";
import { stepRows } from "../row-keys.ts";
import {
  type BoardSection,
  type RowGroup,
  type SectionId,
  type TaskAgent,
  type TaskLists,
  boardSections,
  groupsOf,
  projectsOf,
  scopedTo,
} from "./sections.ts";
import { useFocusKept } from "./focus-kept.ts";
import { TaskRow } from "./TaskRow.tsx";
import "./tasks.css";

type Heading = {
  title: string;
  hint: string | null;
  tone: Tone;
  empty: string;
  /** Which of its list's tasks are read when it is cut short, the oldest if left out, and what the list is of. */
  end?: "newest";
  of?: string;
};

const HEADINGS: Readonly<Record<SectionId, Heading>> = {
  needs: {
    title: "Needs you",
    hint: "A person decides next",
    tone: "attention",
    empty: "No task waits on you.",
  },
  progress: {
    title: "In progress",
    hint: "An agent holds it",
    tone: "accent",
    empty: "No task is being worked on.",
    of: " tasks an agent holds",
  },
  available: {
    title: "Available",
    hint: null,
    tone: "neutral",
    empty: "No task is waiting to start.",
  },
  done: {
    title: "Done, last 24 hours",
    hint: null,
    tone: "positive",
    empty: "Nothing finished in the last 24 hours.",
    end: "newest",
  },
};

const ALL = "all";
/** A project's segment, kept apart from `ALL` whatever the project is called. */
const segmentOf = (project: string) => `project:${project}`;

const TITLE = "a.task-row-title";

/** The row now drawn for the task whose row was `gone`, as it is drawn anew in another group. */
function sameTask(board: HTMLElement, gone: Element) {
  const id = gone.closest("[data-task]")?.getAttribute("data-task");
  return [...board.querySelectorAll<HTMLElement>(TITLE)].find(
    (title) => title.closest("[data-task]")?.getAttribute("data-task") === id,
  );
}

export type TaskBoardProps = {
  /** Left out until they are read. */
  tasks?: TaskLists | undefined;
  /** The fleet's agents; left out while they can't be read. */
  agents?: readonly TaskAgent[] | undefined;
  /** The tasks or the fleet may have changed since they were read. */
  isStale?: boolean;
  /** The clock the rows' ages are counted to. */
  now: number;
  /** Drawn above the sections: what is loading, or what went wrong. */
  children?: ReactNode;
};

/**
 * The Tasks screen: every task by where it stands, of all projects or of one. J, K and the arrows
 * move among the tasks.
 */
export function TaskBoard({ tasks, agents, isStale = false, now, children }: TaskBoardProps) {
  const id = useId();
  const focus = useFocusKept(sameTask);
  const [picked, setPicked] = useState<string>(ALL);
  const sections = useMemo(
    () => (tasks === undefined ? [] : boardSections(tasks, agents, isStale)),
    [tasks, agents, isStale],
  );
  const projects = useMemo(() => projectsOf(sections), [sections]);
  const switched = projects.length > 1;
  // A project whose last task went leaves the switch, and the board shows all of them again.
  const project = switched ? projects.find((name) => segmentOf(name) === picked) : undefined;
  const shown = project === undefined ? sections : scopedTo(sections, project);
  return (
    <section
      className="task-board"
      aria-labelledby={id}
      {...focus}
      onKeyDown={(event) => stepRows(event, TITLE)}
    >
      <header className="task-board-head">
        <h1 id={id}>Tasks</h1>
        {switched && (
          <SegmentedControl
            mode="radio"
            label="Project"
            items={[
              ...projects.map((name) => ({ id: segmentOf(name), label: name })),
              { id: ALL, label: "All projects" },
            ]}
            selected={project === undefined ? ALL : picked}
            onSelect={setPicked}
          />
        )}
      </header>
      <ScrollPane label="Tasks by where they stand">
        <div className="task-board-body">
          {children}
          {shown.map((section) => (
            <Section
              key={section.id}
              section={section}
              now={now}
              scoped={project !== undefined}
              withProject={switched && project === undefined}
            />
          ))}
        </div>
      </ScrollPane>
    </section>
  );
}

type GroupsProps = { groups: readonly RowGroup[]; now: number; withProject: boolean };

function Groups({ groups, now, withProject }: GroupsProps) {
  return groups.map(({ row, under }) => (
    <li key={row.id}>
      <TaskRow row={row} now={now} withProject={withProject} />
      {under.length > 0 && (
        <ul className="task-subrows" aria-label={`Subtasks of ${row.title}`}>
          <Groups groups={under} now={now} withProject={withProject} />
        </ul>
      )}
    </li>
  ));
}

type SectionProps = {
  section: BoardSection;
  now: number;
  /** Only one project's tasks are drawn. */
  scoped: boolean;
  withProject: boolean;
};

function Section({ section, now, scoped, withProject }: SectionProps) {
  const id = useId();
  const { rows, isWhole, cut, unplaced } = section;
  const { title, hint, tone, empty, end = "oldest", of = "" } = HEADINGS[section.id];
  const among = scoped ? " in all projects" : "";
  const left = scoped ? unplaced : 0;
  return (
    <section className="task-section" aria-labelledby={id}>
      <header className="task-section-head">
        <h2 id={id}>{title}</h2>
        <span className="task-section-count" data-tone={rows.length === 0 ? "neutral" : tone}>
          {`${rows.length}${isWhole ? "" : "+"}`}
        </span>
        {hint !== null && <span>{hint}</span>}
      </header>
      {rows.length > 0 && (
        <ul className="task-rows" aria-labelledby={id}>
          <Groups groups={groupsOf(rows)} now={now} withProject={withProject} />
        </ul>
      )}
      {rows.length === 0 && left === 0 && isWhole && <p>{empty}</p>}
      {rows.length === 0 && !isWhole && cut === null && <p>Not every task could be checked.</p>}
      {left > 0 && (
        <p>{`${left} with no project ${left === 1 ? "is" : "are"} under All projects.`}</p>
      )}
      {cut !== null && <p>{`Only the ${end} ${cut.read} of ${cut.of}${of}${among} were read.`}</p>}
    </section>
  );
}
