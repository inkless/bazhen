import { ErrorState } from "@bazhen/web-ui/ErrorState.tsx";
import { Skeleton } from "@bazhen/web-ui/Skeleton.tsx";
import { useFleet } from "../../subjects/fleet.ts";
import { useTasks } from "../../subjects/tasks.ts";
import { useClock } from "../live.ts";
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
  if (tasks.status === "loading" || fleet.status === "loading") {
    return (
      <TaskBoard now={clock}>
        <Skeleton label="Loading the tasks" />
      </TaskBoard>
    );
  }
  return (
    <TaskBoard tasks={tasks.data} agents={fleet.data?.agents} now={clock}>
      {tasks.status === "error" && <ErrorState message={tasks.error.message} />}
      {fleet.status === "error" && <ErrorState message={fleet.error.message} />}
    </TaskBoard>
  );
}
