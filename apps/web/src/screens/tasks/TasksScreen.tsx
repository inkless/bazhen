import { ErrorState } from "@bazhen/web-ui/ErrorState.tsx";
import { Skeleton } from "@bazhen/web-ui/Skeleton.tsx";
import { useFleet } from "../../subjects/fleet.ts";
import { useTasks } from "../../subjects/tasks.ts";
import { projectName, useProjects } from "../../shell/project.tsx";
import { useClock } from "../live.ts";
import { TaskBoard } from "./TaskBoard.tsx";

/** How often the rows' ages move on. */
const TICK_MS = 30_000;

/**
 * The Tasks screen, live. It waits for the fleet too, which names the agents on each task. `now`
 * pins the clock its ages are counted to.
 */
export function TasksScreen({ now }: { now?: number }) {
  const tasks = useTasks();
  const fleet = useFleet();
  const clock = useClock(TICK_MS, now);
  const { current } = useProjects();
  const agents = fleet.status === "loading" ? undefined : fleet.data?.agents;
  if (tasks.status === "loading" || fleet.status === "loading") {
    return (
      <TaskBoard now={clock}>
        <Skeleton label="Loading the tasks" />
      </TaskBoard>
    );
  }
  const startsIn = current?.name === projectName("") ? undefined : current?.name;
  return (
    <TaskBoard tasks={tasks.data} agents={agents} startsIn={startsIn} now={clock}>
      {tasks.status === "error" && (
        <ErrorState message={`Can't read the tasks: ${tasks.error.message}`} />
      )}
      {fleet.status === "error" && (
        <ErrorState message={`Can't read the fleet: ${fleet.error.message}`} />
      )}
    </TaskBoard>
  );
}
