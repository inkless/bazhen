import { Button } from "@bazhen/web-ui/Button.tsx";
import { Select } from "@bazhen/web-ui/Select.tsx";
import type { Tone } from "@bazhen/web-ui/tone.ts";
import {
  memo,
  type ReactNode,
  type UIEvent,
  useCallback,
  useId,
  useLayoutEffect,
  useMemo,
} from "react";
import { scrollPaneIn } from "../../shell/ScrollPane.tsx";
import type { Paged, PagedLists } from "../../subjects/paged.ts";
import type { ListedTask, StateList } from "../../subjects/task-list.ts";
import { taskName } from "../../subjects/tasks.ts";
import { ListEnd } from "../list/ListEnd.tsx";
import { ListPage, ListSection } from "../list/ListPage.tsx";
import { EVERY } from "../../shell/project.tsx";
import { ProjectSwitch } from "../list/ProjectSwitch.tsx";
import { WHENS } from "../list/when.ts";
import { stepRows } from "../row-keys.ts";
import type { BoardChoices, BoardList } from "./choices.tsx";
import {
  type BoardProject,
  type RowGroup,
  type TaskAgent,
  groupsOf,
  projectSaid,
  rowsOf,
} from "./sections.ts";
import { useFocusKept } from "./focus-kept.ts";
import { TaskRow } from "./TaskRow.tsx";
import "./tasks.css";

/** Each state's part of the board, in the order they are drawn. */
const PARTS: readonly { list: StateList; title: string; tone: Tone }[] = [
  { list: "held", title: "In progress", tone: "accent" },
  { list: "available", title: "Available", tone: "neutral" },
  { list: "done", title: "Done", tone: "positive" },
  { list: "putOff", title: "Put off", tone: "neutral" },
  { list: "cancelled", title: "Cancelled", tone: "neutral" },
];

const STATES = [
  { id: "any", label: "Any state" },
  { id: "held", label: "In progress" },
  { id: "available", label: "Available" },
  { id: "putOff", label: "Put off" },
  { id: "done", label: "Done" },
  { id: "cancelled", label: "Cancelled" },
] as const;

const NO_PROJECTS: readonly BoardProject[] = [];

const TITLE = "a.task-row-title";

/** The row now drawn for the task whose row was `gone`, as it is drawn anew in another group. */
function sameTask(board: HTMLElement, gone: Element) {
  const id = gone.closest("[data-task]")?.getAttribute("data-task");
  return [...board.querySelectorAll<HTMLElement>(TITLE)].find(
    (title) => title.closest("[data-task]")?.getAttribute("data-task") === id,
  );
}

export type TaskBoardProps = {
  choices: BoardChoices;
  /** The tasks as the choices ask for them; none while they, or what names their agents, aren't read. */
  lists?: Omit<PagedLists<BoardList, ListedTask>, "failed" | "readAgain"> | undefined;
  /** The fleet's agents; left out while they can't be read. */
  agents?: readonly TaskAgent[] | undefined;
  /** The projects and No project, in the person's order; left out until they are read. */
  projects?: readonly BoardProject[] | undefined;
  /** The id of the project whose tasks alone are drawn; left out for every one's. */
  project?: string | undefined;
  /** The clock the rows' ages are counted to. */
  now: number;
  /** Whether it isn't known yet which project is picked, so nothing can be searched for. */
  isWaiting?: boolean;
  /** What a search found, in place of the parts; undefined where nothing is typed. */
  results?: ReactNode;
  /** Drawn above the parts: what is loading, or what went wrong. */
  children?: ReactNode;
};

/**
 * The Tasks screen: a box that searches the tasks and their files, and under it what goes on now and
 * what was done last, or every task there is by its state, of all projects or of one. J, K and the
 * arrows move among the tasks.
 */
export function TaskBoard({
  choices,
  lists,
  agents,
  projects = NO_PROJECTS,
  project,
  now,
  isWaiting = false,
  results,
  children,
}: TaskBoardProps) {
  const focus = useFocusKept(sameTask);
  const { query, find, state, when, narrow, pick, isAll, showAll, topOf, scrolled } = choices;
  const read = lists?.read?.lists;
  const isSearch = results !== undefined;
  const of = JSON.stringify([project, state, when, isSearch && query.trim()]);
  const isRead = read !== undefined;
  const isDrawn = isSearch || isRead;
  useLayoutEffect(() => {
    const pane = focus.ref.current && scrollPaneIn(focus.ref.current);
    if (isDrawn) pane?.scrollTo(0, topOf(of));
  }, [focus.ref, topOf, of, isDrawn]);
  const named = project === undefined && projects.length > 1 ? projects : undefined;
  const drawn = PARTS.flatMap((part) => {
    const list = read?.get(part.list);
    return list === undefined || list.rows.length === 0 ? [] : [{ ...part, tasks: list }];
  });
  const every = read?.get("every");
  const shown = drawn.reduce((sum, { tasks }) => sum + tasks.rows.length, 0);
  return (
    <ListPage
      title="Tasks"
      sections={isSearch ? "Tasks found" : "Tasks by where they stand"}
      data-search="wide"
      choice={
        <>
          <ProjectSwitch
            title="Show tasks of"
            projects={projects}
            selected={project ?? EVERY.id}
            onSelect={pick}
          />
          <div className="list-page-choices">
            <Select
              label="State"
              choices={STATES}
              selected={state}
              onSelect={({ id }) => narrow({ state: id })}
            />
            <Select
              label="Time"
              choices={WHENS}
              selected={when}
              onSelect={({ id }) => narrow({ when: id })}
            />
          </div>
        </>
      }
      search={
        isWaiting
          ? "later"
          : { label: "Search tasks and their pages", value: query, onChange: find }
      }
      {...focus}
      onKeyDown={(event) => stepRows(event, TITLE)}
      onScrollCapture={({ target, currentTarget }: UIEvent) => {
        const pane = scrollPaneIn(currentTarget);
        if (pane !== null && target === pane) scrolled(of, pane.scrollTop);
      }}
    >
      {results ?? (
        <>
          {children}
          {isAll && isRead && every === undefined && (
            <p>
              <Button variant="link" onPress={() => showAll(false)}>
                In progress and lately done
              </Button>
            </p>
          )}
          {lists !== undefined &&
            drawn.map(({ list, title, tone, tasks }) => (
              <Part
                key={list}
                list={list}
                title={every !== undefined && list === "done" ? "Done lately" : title}
                tone={tone}
                tasks={tasks}
                isCut={every !== undefined && list === "done"}
                agents={list === "held" ? agents : undefined}
                now={now}
                named={named}
                onMore={lists.readMore}
              />
            ))}
          {isRead && drawn.length === 0 && (every?.count ?? 0) === 0 && <p>No task fits that.</p>}
          {every !== undefined && every.count > shown && (
            <p>
              <Button variant="link" onPress={() => showAll(true)}>
                {`All ${every.count.toLocaleString("en")} ${every.count === 1 ? "task" : "tasks"}`}
              </Button>
            </p>
          )}
        </>
      )}
    </ListPage>
  );
}

type GroupsProps = {
  groups: readonly RowGroup[];
  now: number;
  /** The projects its rows name theirs from, on a board of more than one; left out where none does. */
  named: readonly BoardProject[] | undefined;
};

/** Not drawn again as the fleet changes, which it does all the time: there may be thousands. */
const Groups = memo(function Groups({ groups, now, named }: GroupsProps) {
  return groups.map(({ row, partOf, isLined, under }) => (
    <li key={row.id}>
      <TaskRow
        row={row}
        now={now}
        project={named && projectSaid(row, named)}
        partOf={partOf}
        isLined={isLined}
      />
      {under.length > 0 && (
        <ul
          className="task-subrows"
          aria-label={`Subtasks of ${taskName(row)}`}
          data-lined={under.every((part) => part.isLined)}
        >
          <Groups groups={under} now={now} named={named} />
        </ul>
      )}
    </li>
  ));
});

type PartProps = {
  list: StateList;
  title: string;
  tone: Tone;
  tasks: Paged<ListedTask>;
  /** Only its first tasks are drawn. */
  isCut: boolean;
  /** Those its tasks may be held by; left out where none is, or while they can't be read. */
  agents: readonly TaskAgent[] | undefined;
  now: number;
  named: GroupsProps["named"];
  onMore: (list: BoardList) => void;
};

function Part({ list, title, tone, tasks, isCut, agents, now, named, onMore }: PartProps) {
  const id = useId();
  const { rows } = tasks;
  // The other lists are in an order that says something, as what was done last: they keep it.
  const isTree = list === "held";
  const groups = useMemo(() => groupsOf(rowsOf(rows, agents), isTree), [rows, agents, isTree]);
  const more = useCallback(() => onMore(list), [onMore, list]);
  return (
    <ListSection
      id={id}
      title={title}
      aside={
        <span className="list-section-count" data-tone={tone}>
          {tasks.count.toLocaleString("en")}
        </span>
      }
    >
      <ul className="task-rows" aria-labelledby={id}>
        <Groups groups={groups} now={now} named={named} />
      </ul>
      {!isCut && <ListEnd list={tasks} rest="the rest of these tasks" onMore={more} />}
    </ListSection>
  );
}
