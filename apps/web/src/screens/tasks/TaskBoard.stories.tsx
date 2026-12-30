import { ErrorState } from "@bazhen/web-ui/ErrorState.tsx";
import { Skeleton } from "@bazhen/web-ui/Skeleton.tsx";
import type { StoryMeta } from "@bazhen/web-ui/story-kit.tsx";
import { useMemo } from "react";
import { NOW, ago } from "../fleet/fleet.fixture.ts";
import { aProject, noProject } from "../../shell/projects.fixture.ts";
import { NOW as SEARCH_NOW } from "../../subjects/notebook.fixture.ts";
import { answerOf, namedTask, RELOAD } from "../../subjects/search.fixture.ts";
import type { Narrowed as Narrowing, Search } from "../../subjects/search.ts";
import { SearchResults, type SearchResultsProps } from "../search/SearchResults.tsx";
import { readLists, type Stood } from "./board.fixture.ts";
import { type Narrowed, useBoardChoices } from "./choices.tsx";
import type { TaskAgent } from "./sections.ts";
import { TaskBoard, type TaskBoardProps } from "./TaskBoard.tsx";
import {
  availableTask,
  finishedTask,
  heldTask,
  linked,
  linkChip,
  pullChip,
  pullName,
  taskAgent,
} from "./tasks.fixture.ts";

export default { title: "Tasks", component: TaskBoard } satisfies StoryMeta;

/** The short id of the task `id` in a story: a project's letters, and its number. */
const shortIdOf = (id: string, project: string | null) =>
  `${project === "fern" ? "FN" : "LK"}-${200 + Number(id)}`;

const titled = <T extends { id: string; title: string; project: string | null }>(
  title: string,
  row: T,
): T => ({ ...row, title, shortId: shortIdOf(row.id, row.project) });

const AGENTS: readonly TaskAgent[] = [
  taskAgent("LK-202"),
  taskAgent("lark-rev"),
  taskAgent("LK-201"),
  taskAgent("LK-203"),
  taskAgent("FN-204"),
];

const TASKS: Stood = {
  held: [
    titled("Move the sync tables to the new schema", heldTask("1", ["LK-201"])),
    titled("Sync conflicts resolve without a reload", heldTask("2", ["LK-202"])),
    titled("The rail keeps its width", heldTask("3", ["LK-203", "lark-rev"], 2)),
    titled("Import: resume after a failed file", {
      ...heldTask("4", ["FN-204"]),
      project: "fern",
    }),
    titled("Trim the cache on startup", heldTask("5", ["ended"])),
  ],
  available: [
    titled("Import: drop a whole folder", availableTask("6", { project: "fern" })),
    titled("Document the sync protocol", availableTask("7", { createdAt: ago(518_400) })),
    titled(
      "Drop the old tables",
      availableTask("10", {
        project: "lark",
        waitsOn: [
          {
            id: "1",
            shortId: "LK-201",
            title: "Move the sync tables to the new schema",
            stands: "held",
          },
          {
            id: "2",
            shortId: "LK-202",
            title: "Sync conflicts resolve without a reload",
            stands: "held",
          },
        ],
        waitsOnCount: 2,
      }),
    ),
  ],
  putOff: [
    titled(
      "Retire the old export",
      availableTask("11", { project: "lark", createdAt: ago(777_600) }),
    ),
    titled(
      "Empty-state pictures",
      availableTask("12", {
        project: "fern",
        waitsOn: [
          { id: "6", shortId: "FN-206", title: "Import: drop a whole folder", stands: "available" },
        ],
        waitsOnCount: 1,
      }),
    ),
  ],
  finished: [
    titled("Bump prost to 0.13", finishedTask("8", { project: "lark" })),
    titled(
      "Export through the old writer",
      finishedTask("9", { outcome: "cancelled", project: "fern" }),
    ),
  ],
};

const LONG_PROJECT = "a-project-in-a-folder-with-a-very-long-name-and-nowhere-to-break-it";
const PROJECTS = [aProject("lark"), aProject("fern"), aProject(LONG_PROJECT), noProject()];

const WAYS = [
  "The rail keeps its width",
  "Import: drop a whole folder",
  "Export one page as text",
  "Search finds a word in a heading",
  "The clock follows the time zone",
  "Sync tells two edits of one line apart, whichever window made them first",
];

/** As many tasks as a project has after a year: `done` finished, and a tenth as many put off. */
const many = (done: number): Stood => ({
  ...TASKS,
  putOff: Array.from({ length: done / 10 }, (_, n) =>
    titled(
      WAYS[n % WAYS.length] ?? "",
      availableTask(String(3000 + n), { project: "lark", createdAt: ago(86_400 * (n + 9)) }),
    ),
  ),
  finished: Array.from({ length: done }, (_, n) =>
    titled(
      WAYS[(n * 5) % WAYS.length] ?? "",
      finishedTask(String(done - n), {
        project: n % 3 === 0 ? "fern" : "lark",
        outcome: n % 13 === 12 ? "cancelled" : "done",
        finishedAt: ago(7200 * (n + 1)),
      }),
    ),
  ),
});

type BoardProps = Pick<TaskBoardProps, "agents" | "project" | "isWaiting" | "children"> & {
  tasks?: Stood;
  /** Every task is drawn, not what goes on now. */
  isAll?: boolean;
  narrowed?: Partial<Narrowed>;
  projects?: TaskBoardProps["projects"];
  /** What is typed in its box, and what was found for it. */
  query?: string;
  found?: Pick<SearchResultsProps, "fewer" | "wider"> & { sought: Narrowing; search: Search };
};

const noMore = () => undefined;

function Board({
  tasks,
  isAll = false,
  narrowed,
  projects = PROJECTS,
  query = "",
  found,
  ...props
}: BoardProps) {
  const choices = { ...useBoardChoices(), isAll, query, ...narrowed };
  const read = useMemo(() => tasks && readLists(tasks, isAll), [tasks, isAll]);
  return (
    <TaskBoard
      {...props}
      choices={choices}
      lists={read && { read, readMore: noMore }}
      projects={projects}
      now={NOW}
      results={
        found && (
          <SearchResults
            searching={{
              held: {
                sought: { find: query, of: "tasks", ...found.sought },
                found: found.search,
                at: NOW,
                turn: 0,
                isAllNames: false,
                called: new Map(),
                isReadOn: false,
              },
              isSearching: false,
              failure: null,
              again: noMore,
              readMore: undefined,
              moreNames: noMore,
              moreCalled: noMore,
            }}
            fewer={found.fewer}
            wider={found.wider ?? null}
            now={SEARCH_NOW}
            onSeek={noMore}
          />
        )
      }
    />
  );
}

/** What goes on now of two projects, one task held by an agent the fleet doesn't list. */
export const Full = () => <Board tasks={TASKS} agents={AGENTS} />;

/** One project's tasks alone. */
export const InProject = () => (
  <Board
    tasks={{ available: TASKS.available?.slice(2) ?? [], held: TASKS.held?.slice(0, 3) ?? [] }}
    agents={AGENTS}
    project="proj-lark"
  />
);

const YEAR = many(1200);

/** What a project of many tasks opens with: the five done last, and the way to the rest. */
export const Many = () => <Board tasks={YEAR} agents={AGENTS} />;

/** Every task of many, the first hundred of each state. */
export const ManyAll = () => <Board tasks={YEAR} isAll agents={AGENTS} />;

/** Ten times as many. */
const TEN_YEARS = many(12_000);
export const ManyMoreAll = () => <Board tasks={TEN_YEARS} isAll agents={AGENTS} />;

/** Narrowed to one state and a time. */
export const Narrow = () => (
  <Board
    tasks={{ putOff: TASKS.putOff ?? [] }}
    isAll
    narrowed={{ state: "putOff", when: "month" }}
    agents={AGENTS}
  />
);

/** The page after those drawn couldn't be read. */
export const RestFailed = () => {
  const { key, lists } = readLists({ finished: TASKS.finished?.slice(0, 1) ?? [] }, true);
  const done = lists.get("done");
  const more = { why: "couldn't reach the daemon" };
  const cut = done && { ...done, count: 1200, next: "1", more };
  return (
    <TaskBoard
      choices={useBoardChoices()}
      lists={{
        read: { key, lists: cut === undefined ? lists : new Map(lists).set("done", cut) },
        readMore: noMore,
      }}
      projects={PROJECTS}
      now={NOW}
    />
  );
};

/** Tasks with links: more than a row shows, more and longer labels than it does, and none. */
export const Links = () => (
  <Board
    tasks={{
      held: [
        linked(
          titled("Move the sync tables to the new schema", heldTask("1", ["lark-3"])),
          [
            linkChip(
              pullName(431),
              [
                { text: "CI failing", tone: "danger" },
                { text: "changes requested", tone: "caution" },
                { text: "touches the sync tables and their data", tone: "neutral" },
              ],
              7,
            ),
            pullChip(432, "approved, waits for the freeze to end", "attention"),
            pullChip(433, "CI running", "accent"),
          ],
          2,
        ),
        linked(titled("Sync conflicts resolve without a reload", heldTask("2", ["lark-3"])), [
          linkChip(pullName(440), [
            { text: "needs a rebase", tone: "caution" },
            { text: "2 comments", tone: "accent" },
          ]),
          linkChip("LK-91", [{ text: "In review", tone: "accent" }]),
        ]),
      ],
      available: [
        linked(titled("Import: drop a whole folder", availableTask("6")), [linkChip("Icons")]),
        linked(titled("Document the sync protocol", availableTask("7")), [
          linkChip("code.example/lark/t…/a/long/way/down/431"),
        ]),
      ],
      finished: [
        linked(titled("Bump prost to 0.13", finishedTask("8")), [
          pullChip(419, "merged", "positive"),
        ]),
      ],
    }}
    agents={AGENTS}
  />
);

/** No task at all. */
export const Empty = () => <Board tasks={{}} agents={[]} />;

/** `row` as a subtask of the story's task `id`. */
const partOf = <T extends { project: string | null }>(id: string, row: T) => ({
  ...row,
  parentTaskId: id,
  parentShortId: shortIdOf(id, row.project),
});

/**
 * Subtasks under their parent, to the fifth level, in rows of every height; one whose parent has no
 * number, and one whose parent isn't in the list.
 */
export const Subtasks = () => (
  <Board
    tasks={{
      held: [
        titled("The rail keeps its width", heldTask("1", ["lark-rev"])),
        linked(titled("Sync works offline", heldTask("2", ["LK-202"])), [
          pullChip(431, "CI running", "accent"),
        ]),
        partOf("2", titled("Resolve conflicts without a reload", heldTask("3", ["LK-203"]))),
        partOf(
          "2",
          linked(
            titled(
              "Move the sync tables to the new schema, and say plainly on every device which of them have moved and which are still to come",
              heldTask("4", ["LK-201"]),
            ),
            [pullChip(440, "needs a rebase", "caution")],
          ),
        ),
        partOf("4", titled("Try it on a copy of staging", heldTask("5", ["LK-201"]))),
        partOf("5", titled("Count the rows before and after", heldTask("6", ["LK-201"]))),
        partOf("6", titled("Count them on a phone", heldTask("7", ["LK-201"]))),
        partOf("4", titled("Drop the old tables", heldTask("8", ["LK-203"]))),
        partOf("2", titled("Say when it was last in step", heldTask("9", ["LK-202"]))),
        { ...heldTask("10", ["lark-rev"]), title: "A task without a number" },
        {
          ...partOf("10", titled("A part of it", heldTask("11", ["lark-rev"]))),
          parentShortId: null,
        },
        partOf("90", titled("Say which window won", heldTask("12", ["LK-203"]))),
      ],
    }}
    agents={AGENTS}
  />
);

/** Subtasks nobody works on, which say what they are part of, under that task or not. */
export const SubtasksInOtherLists = () => (
  <Board
    isAll
    tasks={{
      held: [titled("Sync works offline", heldTask("2", ["LK-202"]))],
      available: [
        titled("Document the sync protocol", availableTask("3", { project: "lark" })),
        partOf("3", titled("Draw its states", availableTask("4", { project: "lark" }))),
        partOf(
          "2",
          titled(
            "Say on every device when it was last in step, and what it still waits for before it is again",
            availableTask("5", { project: "lark" }),
          ),
        ),
      ],
      finished: [
        partOf("2", titled("Drop the old tables", finishedTask("6", { project: "lark" }))),
        partOf(
          "2",
          linked(titled("Move the sync tables", finishedTask("7", { project: "lark" })), [
            pullChip(419, "merged", "positive"),
          ]),
        ),
        titled("Bump prost to 0.13", finishedTask("8", { project: "lark" })),
        partOf(
          "2",
          titled(
            "Lock the note while it syncs",
            finishedTask("9", { project: "lark", outcome: "cancelled" }),
          ),
        ),
      ],
      putOff: [partOf("2", titled("Try it on a train", availableTask("10", { project: "lark" })))],
    }}
    agents={AGENTS}
  />
);

/** One project: no switch, and no project on the rows. */
export const OneProject = () => (
  <Board
    tasks={{ held: TASKS.held?.slice(0, 3) ?? [] }}
    projects={PROJECTS.slice(0, 1)}
    agents={AGENTS}
  />
);

const LONG: Stood = {
  held: [
    titled(
      "Reconnect after the daemon restarts without losing the scrollback of a terminal that nobody is looking at",
      { ...heldTask("1", ["long", "lark-3"], 5), project: LONG_PROJECT },
    ),
  ],
  available: [titled("x".repeat(200), availableTask("2", { project: "lark" }))],
};

/** Titles, a name and a project longer than their row. */
export const LongWords = () => (
  <Board
    tasks={LONG}
    agents={[
      taskAgent("lark-3"),
      taskAgent("long", {
        label: "@an-agent-whose-name-was-typed-by-somebody-with-a-lot-to-say-about-it",
      }),
    ]}
  />
);

/** What a search found, in place of the parts. */
export const Found = () => (
  <Board
    query="reload button"
    project="proj-lark"
    agents={AGENTS}
    found={{
      sought: { project: "lark" },
      search: answerOf(
        RELOAD.filter(({ task }) => task !== null),
        {
          names: [namedTask(214, "The reload button stays")],
          elsewhere: [{ project: "fern", count: 2 }],
        },
      ),
      fewer: null,
    }}
  />
);

/** No task of the state and time chosen has the words, and some of any have. */
export const FoundNoneOfThat = () => (
  <Board
    query="reload button"
    project="proj-lark"
    narrowed={{ state: "putOff", when: "month" }}
    agents={AGENTS}
    found={{
      sought: { project: "lark", state: "put_off", since: "2026-11-26" },
      search: answerOf([]),
      fewer: [],
      wider: 12,
    }}
  />
);

/** Before the tasks and the fleet are read. */
export const Loading = () => (
  <Board isWaiting>
    <Skeleton label="Loading the tasks" delay={0} />
  </Board>
);

/** The tasks read, the fleet not: no agent has a name, under what went wrong. */
export const FleetFailed = () => (
  <Board tasks={TASKS} projects={[]}>
    <ErrorState message="Couldn't read the fleet: this view is too large for the daemon to send" />
  </Board>
);
