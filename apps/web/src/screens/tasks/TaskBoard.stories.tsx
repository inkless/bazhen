import { ErrorState } from "@bazhen/web-ui/ErrorState.tsx";
import { Skeleton } from "@bazhen/web-ui/Skeleton.tsx";
import { Pressed, type StoryMeta } from "@bazhen/web-ui/story-kit.tsx";
import { NOW, ago } from "../fleet/fleet.fixture.ts";
import type { TaskAgent, TaskLists } from "./sections.ts";
import { TaskBoard } from "./TaskBoard.tsx";
import { availableTask, finishedTask, heldTask, taskAgent, taskLists } from "./tasks.fixture.ts";

export default { title: "Tasks", component: TaskBoard } satisfies StoryMeta;

const titled = <T extends { title: string }>(title: string, row: T): T => ({ ...row, title });

const AGENTS: readonly TaskAgent[] = [
  taskAgent("lark-3"),
  taskAgent("lark-6", {
    needsYou: true,
    activity: "needs_approval",
    headline: { text: "Wants to run the migration against staging.", at: ago(40) },
  }),
  taskAgent("lark-7", {
    activity: "failed",
    headline: { text: "The e2e suite fails on the rail's width.", at: ago(300) },
  }),
  taskAgent("fern-2", {
    activity: "idle",
    headline: null,
    stateChangedAt: ago(7200),
  }),
];

const TASKS = taskLists({
  held: [
    titled("Move the sync tables to the new schema", heldTask("1", ["lark-6", "lark-3"])),
    titled("Sync conflicts resolve without a reload", heldTask("2", ["lark-3"])),
    titled("The rail keeps its width", heldTask("3", ["lark-7", "lark-3", "lark-6"], 2)),
    titled("Import: resume after a failed file", {
      ...heldTask("4", ["fern-2"]),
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
            shortId: null,
            title: "Move the sync tables to the new schema",
            stands: "held",
          },
          {
            id: "2",
            shortId: null,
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
          { id: "6", shortId: null, title: "Import: drop a whole folder", stands: "available" },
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

/** A task in every section, of two projects, one held by an agent the fleet doesn't list. */
export const Full = () => <TaskBoard tasks={TASKS} agents={AGENTS} now={NOW} />;

/** Started in the project the rail is at. */
export const StartsInProject = () => (
  <TaskBoard tasks={TASKS} agents={AGENTS} startsIn="lark" now={NOW} />
);

/** The backlog, drawn after the tasks that are ready and those that wait. */
export const Backlog = () => (
  <Pressed names={["Show 2 more in the backlog"]}>
    <TaskBoard tasks={TASKS} agents={AGENTS} now={NOW} />
  </Pressed>
);

/** No task in any section. */
export const Empty = () => <TaskBoard tasks={taskLists()} agents={[]} now={NOW} />;

/** Subtasks under their parent, but where one needs you and its parent doesn't. */
export const Subtasks = () => (
  <TaskBoard
    tasks={taskLists({
      held: [
        titled("The rail keeps its width", heldTask("1", ["lark-7"])),
        titled("Sync works offline", heldTask("2", ["lark-3"])),
        titled("Resolve conflicts without a reload", {
          ...heldTask("3", ["lark-3"]),
          parentTaskId: "2",
        }),
        titled("Move the sync tables", { ...heldTask("4", ["lark-6"]), parentTaskId: "2" }),
        titled("Try it on a copy of staging", { ...heldTask("5", ["lark-6"]), parentTaskId: "4" }),
      ],
    })}
    agents={AGENTS}
    now={NOW}
  />
);

/** Every task in one project: no switch, and no project on the rows. */
export const OneProject = () => (
  <TaskBoard
    tasks={{
      ...TASKS,
      held: TASKS.held.slice(0, 3),
      heldCount: 3,
      available: [],
      putOff: [],
      finished: [],
    }}
    agents={AGENTS}
    now={NOW}
  />
);

const LONG_PROJECT = "a-project-in-a-folder-with-a-very-long-name-and-nowhere-to-break-it";

const LONG: TaskLists = taskLists({
  held: [
    titled(
      "Reconnect after the daemon restarts without losing the scrollback of a terminal that nobody is looking at",
      { ...heldTask("1", ["long", "lark-3"], 5), project: LONG_PROJECT },
    ),
  ],
  available: [titled("x".repeat(200), availableTask("2", { project: "lark" }))],
});

/** Titles, a name, a headline and a project longer than their row. */
export const LongWords = () => (
  <TaskBoard
    tasks={LONG}
    agents={[
      taskAgent("lark-3"),
      taskAgent("long", {
        name: "an-agent-whose-name-was-typed-by-somebody-with-a-lot-to-say-about-it",
        headline: {
          text: "Reading how the holder keeps its buffer, then the client's reconnect, to find where the lines between the last frame and the new attach go. ".repeat(
            2,
          ),
          at: ago(90),
        },
      }),
    ]}
    now={NOW}
  />
);

/** Lists the view cut short. */
export const CutShort = () => (
  <TaskBoard
    tasks={{ ...TASKS, heldCount: 140, availableCount: 212, putOffCount: 70, finishedCount: 75 }}
    agents={AGENTS}
    now={NOW}
  />
);

/** Before the tasks and the fleet are read. */
export const Loading = () => (
  <TaskBoard now={NOW}>
    <Skeleton label="Loading the tasks" delay={0} />
  </TaskBoard>
);

/** The tasks read, the fleet not: none can be said to need you, under what went wrong. */
export const FleetFailed = () => (
  <TaskBoard tasks={TASKS} now={NOW}>
    <ErrorState message="Can't read the fleet: this view is too large for the daemon to send" />
  </TaskBoard>
);
