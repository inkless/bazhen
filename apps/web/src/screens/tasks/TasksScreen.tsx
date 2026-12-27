import { ErrorState } from "@bazhen/web-ui/ErrorState.tsx";
import { Skeleton } from "@bazhen/web-ui/Skeleton.tsx";
import { useFleet } from "../../subjects/fleet.ts";
import { useTasks } from "../../subjects/tasks.ts";
import { useProjects } from "../../shell/project.tsx";
import { useClock } from "../live.ts";
import { TaskBoard } from "./TaskBoard.tsx";

/** How often the rows' ages move on. */
const TICK_MS = 30_000;

/**
 * The Tasks screen, live. It waits for the fleet too, which names the agents on each task, and for
 * the projects it is switched between. `now` pins the clock its ages are counted to.
 */
export function TasksScreen({ now }: { now?: number }) {
  const tasks = useTasks();
  const fleet = useFleet();
  const clock = useClock(TICK_MS, now);
  const { projects, current, isRead } = useProjects();
  const agents = fleet.status === "loading" ? undefined : fleet.data?.agents;
  const isWaiting = fleet.status === "loading" || (fleet.data !== undefined && !isRead);
  if (tasks.status === "loading" || isWaiting) {
    return (
      <TaskBoard now={clock}>
        <Skeleton label="Loading the tasks" />
      </TaskBoard>
    );
  }
  return (
    <TaskBoard
      tasks={tasks.data}
      agents={agents}
      projects={projects}
      startsIn={current?.id}
      now={clock}
    >
      {tasks.status === "error" && (
        <ErrorState message={`Couldn't read the tasks: ${tasks.error.message}`} />
      )}
      {fleet.status === "error" && (
        <ErrorState message={`Couldn't read the fleet: ${fleet.error.message}`} />
      )}
    </TaskBoard>
  );
}
