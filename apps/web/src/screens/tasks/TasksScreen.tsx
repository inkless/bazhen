import { ErrorState } from "@bazhen/web-ui/ErrorState.tsx";
import { Skeleton } from "@bazhen/web-ui/Skeleton.tsx";
import { useFleet } from "../../subjects/fleet.ts";
import type { TaskStands } from "../../subjects/search.ts";
import { useTasks } from "../../subjects/tasks.ts";
import { useProjects } from "../../shell/project.tsx";
import { ALL } from "../list/ProjectSwitch.tsx";
import { timesOf } from "../list/when.ts";
import { useClock } from "../live.ts";
import { Found } from "../search/Found.tsx";
import { useBoardLists } from "./board-lists.ts";
import { type Narrowed, useBoardChoices } from "./choices.tsx";
import { TaskBoard } from "./TaskBoard.tsx";

/** How often the rows' ages move on. */
const TICK_MS = 30_000;

/** Each state the board is narrowed to, as a search takes it. */
const STANDS: Readonly<Record<Narrowed["state"], TaskStands | undefined>> = {
  any: undefined,
  held: "held",
  available: "available",
  putOff: "put_off",
  done: "done",
  cancelled: "cancelled",
};

/**
 * The Tasks screen, live. It waits for the fleet too, which names the agents on each task, and for
 * the projects it is switched between. `now` pins the clock its ages are counted to.
 */
export function TasksScreen({ now }: { now?: number }) {
  const tasks = useTasks();
  const fleet = useFleet();
  const clock = useClock(TICK_MS, now);
  const choices = useBoardChoices();
  const { projects, current, isRead } = useProjects();
  const { query, state, when, pick, narrow } = choices;
  const picked = projects.find(({ id }) => id === (choices.picked ?? current?.id));
  const project = projects.length > 1 ? picked : undefined;
  const isWaiting = fleet.status === "loading" || (fleet.data !== undefined && !isRead);
  const lists = useBoardLists(
    choices,
    project && (project.isNone ? "" : project.name),
    tasks.status === "loading" ? undefined : tasks.data,
    !isWaiting && tasks.status !== "loading",
  );
  const agents = fleet.status === "loading" ? undefined : fleet.data?.agents;
  const isLoading = isWaiting || (lists.read === null && lists.failed === null);
  const results = query.trim() !== "" && !isWaiting && (
    <Found
      sought={{
        find: query,
        project: picked && (picked.isNone ? null : picked.name),
        of: "tasks",
        state: STANDS[state],
        ...timesOf(when, new Date(clock).setHours(0, 0, 0, 0)),
      }}
      box={choices}
      now={clock}
      onEverywhere={() => pick(ALL)}
      onAny={() => narrow({ state: "any", when: "any" })}
    />
  );
  return (
    <TaskBoard
      choices={choices}
      lists={isLoading ? undefined : lists}
      agents={agents}
      projects={isWaiting ? undefined : projects}
      project={project?.id}
      now={clock}
      isWaiting={isWaiting}
      results={results || undefined}
    >
      {isLoading && <Skeleton label="Loading the tasks" />}
      {lists.failed !== null && (
        <ErrorState
          message={`Couldn't read the tasks: ${lists.failed}`}
          onRetry={lists.readAgain}
        />
      )}
      {tasks.status === "error" && (
        <ErrorState message={`Couldn't keep the tasks up to date: ${tasks.error.message}`} />
      )}
      {fleet.status === "error" && (
        <ErrorState message={`Couldn't read the fleet: ${fleet.error.message}`} />
      )}
    </TaskBoard>
  );
}
