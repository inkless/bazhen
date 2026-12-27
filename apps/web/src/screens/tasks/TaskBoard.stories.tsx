import { ErrorState } from "@bazhen/web-ui/ErrorState.tsx";
import { Skeleton } from "@bazhen/web-ui/Skeleton.tsx";
import { Pressed, type StoryMeta } from "@bazhen/web-ui/story-kit.tsx";
import { NOW, ago } from "../fleet/fleet.fixture.ts";
import { aProject, noProject } from "../../shell/projects.fixture.ts";
import type { TaskAgent, TaskLists } from "./sections.ts";
import { TaskBoard, type TaskBoardProps } from "./TaskBoard.tsx";
import {
  availableTask,
  finishedTask,
  heldTask,
  linked,
  pullChip,
  taskAgent,
  taskLists,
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

const TASKS = taskLists({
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
});

const LONG_PROJECT = "a-project-in-a-folder-with-a-very-long-name-and-nowhere-to-break-it";
const PROJECTS = [aProject("lark"), aProject("fern"), aProject(LONG_PROJECT), noProject()];

const Board = (props: Omit<TaskBoardProps, "now" | "projects">) => (
  <TaskBoard {...props} projects={PROJECTS} now={NOW} />
);

/** A task in every section, of two projects, one held by an agent the fleet doesn't list. */
export const Full = () => <Board tasks={TASKS} agents={AGENTS} />;

/** Started in the project the rail is at. */
export const StartsInProject = () => <Board tasks={TASKS} agents={AGENTS} startsIn="proj-lark" />;

/** The backlog, drawn after the tasks that are ready and those that wait. */
export const Backlog = () => (
  <Pressed names={["Show 2 more in the backlog"]}>
    <Board tasks={TASKS} agents={AGENTS} />
  </Pressed>
);

/** Tasks with links: more than a row shows, a long label, and one shown by its address. */
export const Links = () => (
  <Board
    tasks={taskLists({
      held: [
        linked(
          titled("Move the sync tables to the new schema", heldTask("1", ["lark-3"])),
          [
            pullChip(431, "CI failing", "danger"),
            pullChip(432, "approved, waits for the freeze to end", "attention"),
            pullChip(433, "CI running", "accent"),
          ],
          2,
        ),
        linked(titled("Sync conflicts resolve without a reload", heldTask("2", ["lark-3"])), [
          pullChip(440, "needs a rebase", "caution"),
        ]),
      ],
      available: [
        linked(titled("Import: drop a whole folder", availableTask("6")), [
          { name: "Icons", label: null },
        ]),
        linked(titled("Document the sync protocol", availableTask("7")), [
          { name: "code.example/lark/t…/a/long/way/down/431", label: null },
        ]),
      ],
      finished: [
        linked(titled("Bump prost to 0.13", finishedTask("8")), [
          pullChip(419, "merged", "positive"),
        ]),
      ],
    })}
    agents={AGENTS}
  />
);

/** No task in any section. */
export const Empty = () => <Board tasks={taskLists()} agents={[]} />;

/** Subtasks under their parent. */
export const Subtasks = () => (
  <Board
    tasks={taskLists({
      held: [
        titled("The rail keeps its width", heldTask("1", ["lark-rev"])),
        titled("Sync works offline", heldTask("2", ["LK-202"])),
        titled("Resolve conflicts without a reload", {
          ...heldTask("3", ["LK-203"]),
          parentTaskId: "2",
        }),
        titled("Move the sync tables", { ...heldTask("4", ["LK-201"]), parentTaskId: "2" }),
        titled("Try it on a copy of staging", { ...heldTask("5", ["LK-201"]), parentTaskId: "4" }),
      ],
    })}
    agents={AGENTS}
  />
);

/** Every task in one project: no switch, and no project on the rows. */
export const OneProject = () => (
  <Board
    tasks={{
      ...TASKS,
      held: TASKS.held.slice(0, 3),
      heldCount: 3,
      available: [],
      putOff: [],
      finished: [],
    }}
    agents={AGENTS}
  />
);

const LONG: TaskLists = taskLists({
  held: [
    titled(
      "Reconnect after the daemon restarts without losing the scrollback of a terminal that nobody is looking at",
      { ...heldTask("1", ["long", "lark-3"], 5), project: LONG_PROJECT },
    ),
  ],
  available: [titled("x".repeat(200), availableTask("2", { project: "lark" }))],
});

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

/** Lists the view cut short. */
export const CutShort = () => (
  <Board
    tasks={{ ...TASKS, heldCount: 140, availableCount: 212, putOffCount: 70, finishedCount: 75 }}
    agents={AGENTS}
  />
);

/** Before the tasks and the fleet are read. */
export const Loading = () => (
  <Board>
    <Skeleton label="Loading the tasks" delay={0} />
  </Board>
);

/** The tasks read, the fleet not: no agent has a name, under what went wrong. */
export const FleetFailed = () => (
  <TaskBoard tasks={TASKS} projects={[]} now={NOW}>
    <ErrorState message="Couldn't read the fleet: this view is too large for the daemon to send" />
  </TaskBoard>
);
