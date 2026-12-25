import { ErrorState } from "@bazhen/web-ui/ErrorState.tsx";
import { Skeleton } from "@bazhen/web-ui/Skeleton.tsx";
import { useFleet } from "../../subjects/fleet.ts";
import { useTasks } from "../../subjects/tasks.ts";
import { projectName, useProjects } from "../../shell/project.tsx";
import { useClock } from "../live.ts";
import { TaskBoard } from "./TaskBoard.tsx";

/** How often the rows' ages move on. */
const TICK_MS = 30_000;

const isOld = (view: ReturnType<typeof useTasks | typeof useFleet>) =>
  view.status === "error" || (view.status === "ready" && view.stale);

/**
 * The Tasks screen, live. It waits for both the tasks and the fleet, so no task moves up
 * as one that needs you as the page opens. `now` pins the clock its ages are counted to.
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
  // A fleet never read is no old one: it tells the board nothing of any agent.
  const isStale = isOld(tasks) || (agents !== undefined && isOld(fleet));
  const startsIn = current?.name === projectName("") ? undefined : current?.name;
  return (
    <TaskBoard tasks={tasks.data} agents={agents} isStale={isStale} startsIn={startsIn} now={clock}>
      {tasks.status === "error" && (
        <ErrorState message={`Can't read the tasks: ${tasks.error.message}`} />
      )}
      {fleet.status === "error" && (
        <ErrorState message={`Can't read the fleet: ${fleet.error.message}`} />
      )}
    </TaskBoard>
  );
}
