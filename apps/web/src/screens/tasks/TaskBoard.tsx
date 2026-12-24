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
import { TaskRow } from "./TaskRow.tsx";
import "./tasks.css";

type Heading = {
  title: string;
  hint: string | null;
  tone: Tone;
  empty: string;
  /** Which end of its list is read when it is cut short. */
  end: "oldest" | "newest";
};

const HEADINGS: Readonly<Record<SectionId, Heading>> = {
  working: {
    title: "Working",
    hint: null,
    tone: "accent",
    empty: "No task is being worked on.",
    end: "oldest",
  },
  free: {
    title: "No one on it",
    hint: null,
    tone: "neutral",
    empty: "Every open task has someone on it.",
    end: "oldest",
  },
  done: {
    title: "Done",
    hint: "last 24 hours",
    tone: "positive",
    empty: "Nothing finished in the last 24 hours.",
    end: "newest",
  },
};

const ALL = "all";
/** A project's segment, kept apart from `ALL` whatever the project is called. */
const segmentOf = (project: string) => `project:${project}`;

export type TaskBoardProps = {
  /** Left out until they are read. */
  tasks?: TaskLists | undefined;
  /** The fleet's agents; left out while they can't be read. */
  agents?: readonly TaskAgent[] | undefined;
  /** The clock the rows' ages are counted to. */
  now: number;
  /** Drawn at the end of the head, as the button that makes a task. */
  action?: ReactNode;
  /** Drawn above the sections: what is loading, or what went wrong. */
  children?: ReactNode;
};

/**
 * The Tasks screen: every task by where it stands, of all projects or of one. J, K and the arrows
 * move among the tasks.
 */
export function TaskBoard({ tasks, agents, now, action, children }: TaskBoardProps) {
  const id = useId();
  const [picked, setPicked] = useState<string>(ALL);
  const sections = useMemo(
    () => (tasks === undefined ? [] : boardSections(tasks, agents)),
    [tasks, agents],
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
      onKeyDown={(event) => stepRows(event, "a.task-row-title")}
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
        {action !== undefined && <div className="task-actions">{action}</div>}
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
  const { rows, cut, unplaced } = section;
  const { title, hint, tone, empty, end } = HEADINGS[section.id];
  const among = scoped ? " in all projects" : "";
  const left = scoped ? unplaced : 0;
  return (
    <section className="task-section" aria-labelledby={id}>
      <header className="task-section-head">
        <h2 id={id}>{title}</h2>
        <span className="task-section-count" data-tone={tone}>
          {`${rows.length}${cut === null ? "" : "+"}`}
        </span>
        {hint !== null && <span>{hint}</span>}
      </header>
      {rows.length > 0 && (
        <ul className="task-rows" aria-labelledby={id}>
          <Groups groups={groupsOf(rows)} now={now} withProject={withProject} />
        </ul>
      )}
      {rows.length === 0 && left === 0 && cut === null && <p>{empty}</p>}
      {left > 0 && (
        <p>{`${left} with no project ${left === 1 ? "is" : "are"} under All projects.`}</p>
      )}
      {cut !== null && <p>{`Only the ${end} ${cut.read} of ${cut.of}${among} were read.`}</p>}
    </section>
  );
}
