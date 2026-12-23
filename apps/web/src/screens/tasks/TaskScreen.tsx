import { EmptyState } from "@bazhen/web-ui/EmptyState.tsx";
import { ErrorState } from "@bazhen/web-ui/ErrorState.tsx";
import { Skeleton } from "@bazhen/web-ui/Skeleton.tsx";
import { RouteLink } from "../../shell/router.tsx";
import { useFleet } from "../../subjects/fleet.ts";
import { useTask } from "../../subjects/task.ts";
import { isMissing } from "../agent/agent.ts";
import { useClock } from "../live.ts";
import { useTaskCommands } from "./commands.ts";
import { TaskPage, type TaskPageProps } from "./TaskPage.tsx";

/** How often the page's ages move on. */
const TICK_MS = 30_000;

const UNREADABLE = "This page can't read what the daemon says of this task.";

/**
 * The task of `id`, live. It waits for the fleet too, which names the agents on it. `now` pins the
 * clock its ages are counted to.
 */
export function TaskScreen({ id, now }: { id: string; now?: number }) {
  const live = useTask(id);
  const fleet = useFleet();
  const clock = useClock(TICK_MS, now);
  const problem = live.status === "error" ? live.error : null;
  if (problem !== null && isMissing(problem.code)) {
    return (
      <EmptyState title="There's no such task.">
        <RouteLink to={{ name: "tasks" }}>Go to Tasks</RouteLink>
      </EmptyState>
    );
  }
  if (live.status === "loading" || (problem === null && fleet.status === "loading")) {
    return <Skeleton label="Loading the task" />;
  }
  const card = live.data?.card ?? null;
  if (live.data === undefined || card === null) {
    return <ErrorState message={problem?.message ?? UNREADABLE} />;
  }
  return (
    <LiveTask
      task={{ ...live.data, card }}
      isStale={problem !== null}
      agents={fleet.status === "loading" ? undefined : fleet.data?.agents}
      now={clock}
    >
      {problem !== null && <ErrorState message={`Can't read the task: ${problem.message}`} />}
      {fleet.status === "error" && (
        <ErrorState message={`Can't read the fleet: ${fleet.error.message}`} />
      )}
    </LiveTask>
  );
}

type LiveTaskProps = Omit<TaskPageProps, "commands"> & {
  /** It can't be read now, so nothing is asked of it: the page couldn't show what came of it. */
  isStale: boolean;
};

function LiveTask({ isStale, ...page }: LiveTaskProps) {
  const commands = useTaskCommands(page.task);
  return <TaskPage {...page} commands={isStale ? undefined : commands} />;
}
