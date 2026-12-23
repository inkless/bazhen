import { ErrorState } from "@bazhen/web-ui/ErrorState.tsx";
import { Skeleton } from "@bazhen/web-ui/Skeleton.tsx";
import { useFleet } from "../../subjects/fleet.ts";
import { useTasks } from "../../subjects/tasks.ts";
import { useClock } from "../live.ts";
import { NewTask } from "./NewTask.tsx";
import { TaskBoard } from "./TaskBoard.tsx";

/** How often the rows' ages move on. */
const TICK_MS = 30_000;

/**
 * The Tasks screen, live. It waits for both the tasks and the fleet, so no task jumps from In
 * progress to Needs you as the page opens. `now` pins the clock its ages are counted to.
 */
export function TasksScreen({ now }: { now?: number }) {
  const tasks = useTasks();
  const fleet = useFleet();
  const clock = useClock(TICK_MS, now);
  const agents = fleet.status === "loading" ? undefined : fleet.data?.agents;
  const action = <NewTask agents={agents} />;
  if (tasks.status === "loading" || fleet.status === "loading") {
    return (
      <TaskBoard now={clock} action={action}>
        <Skeleton label="Loading the tasks" />
      </TaskBoard>
    );
  }
  return (
    <TaskBoard
      tasks={tasks.data}
      agents={agents}
      agentsFailed={fleet.status === "error"}
      now={clock}
      action={action}
    >
      {tasks.status === "error" && (
        <ErrorState message={`Can't read the tasks: ${tasks.error.message}`} />
      )}
      {fleet.status === "error" && (
        <ErrorState message={`Can't read the fleet: ${fleet.error.message}`} />
      )}
    </TaskBoard>
  );
}
