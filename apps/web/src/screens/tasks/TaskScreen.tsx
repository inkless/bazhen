import { ErrorState } from "@bazhen/web-ui/ErrorState.tsx";
import { Skeleton } from "@bazhen/web-ui/Skeleton.tsx";
import type { SizeClass } from "../../shell/Shell.tsx";
import { useFleet } from "../../subjects/fleet.ts";
import { useTask } from "../../subjects/task.ts";
import { useFolderFiles } from "../../subjects/task-files.ts";
import { isMissing } from "../agent/agent.ts";
import { useClock } from "../live.ts";
import { useTaskCommands } from "./commands.ts";
import { NoSuchTask } from "./NoSuchTask.tsx";
import { useShortAddress } from "./short-address.ts";
import { TaskPage, type TaskPageProps } from "./TaskPage.tsx";

/** How often the page's ages move on. */
const TICK_MS = 30_000;

const UNREADABLE = "This page can't read what the daemon says of this task.";

export type TaskScreenProps = {
  id: string;
  /** The part of the page to open it at; its start where left out. */
  at?: "files" | undefined;
  size: SizeClass;
  now?: number;
};

/**
 * The task of `id`, live: its short id, or its long one, which the address then gives way to the
 * short one for. It waits for the fleet too, which names the agents on it. `now` pins the clock its
 * ages are counted to.
 */
export function TaskScreen({ id, at, size, now }: TaskScreenProps) {
  const live = useTask(id);
  const fleet = useFleet();
  const clock = useClock(TICK_MS, now);
  const problem = live.status === "error" ? live.error : null;
  const isElsewhere = useShortAddress(id, live, { at });
  if (problem !== null && isMissing(problem.code)) return <NoSuchTask />;
  if (
    isElsewhere ||
    live.status === "loading" ||
    (problem === null && fleet.status === "loading")
  ) {
    return <Skeleton label="Loading the task" />;
  }
  const card = live.data?.card ?? null;
  if (live.data === undefined || card === null) {
    return (
      <ErrorState
        message={problem === null ? UNREADABLE : `Couldn't read the task: ${problem.message}`}
      />
    );
  }
  return (
    <LiveTask
      task={{ ...live.data, card }}
      at={at}
      size={size}
      isStale={problem !== null}
      agents={fleet.status === "loading" ? undefined : fleet.data?.agents}
      now={clock}
    >
      {problem !== null && <ErrorState message={`Couldn't read the task: ${problem.message}`} />}
      {fleet.status === "error" && (
        <ErrorState message={`Couldn't read the fleet: ${fleet.error.message}`} />
      )}
    </LiveTask>
  );
}

type LiveTaskProps = Omit<TaskPageProps, "commands" | "files"> & {
  /** It can't be read now, so nothing is asked of it: the page couldn't show what came of it. */
  isStale: boolean;
};

function LiveTask({ isStale, ...page }: LiveTaskProps) {
  const commands = useTaskCommands(page.task);
  const files = useFolderFiles({ of: "task", id: page.task.card.id });
  return <TaskPage {...page} files={files} commands={isStale ? undefined : commands} />;
}
