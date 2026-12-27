import { ErrorState } from "@bazhen/web-ui/ErrorState.tsx";
import { Skeleton } from "@bazhen/web-ui/Skeleton.tsx";
import type { SizeClass } from "../../shell/Shell.tsx";
import { useAgentNames } from "../../subjects/agent-names.ts";
import { useFleet } from "../../subjects/fleet.ts";
import { useTask } from "../../subjects/task.ts";
import { useFolderFiles } from "../../subjects/task-files.ts";
import { isMissing } from "../agent/agent.ts";
import { useClock } from "../live.ts";
import { useTaskCommands } from "./commands.ts";
import { agentOf, agentsIn } from "./known.ts";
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
 * short one for. It waits for the fleet too, which says what the agents on it do. `now` pins the
 * clock its ages are counted to.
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

type LiveTaskProps = Omit<TaskPageProps, "commands" | "files" | "names"> & {
  /** It can't be read now, so nothing is asked of it: the page couldn't show what came of it. */
  isStale: boolean;
};

/** It waits for the names of those on it that the fleet doesn't list, as those that have ended. */
function LiveTask({ isStale, children, ...page }: LiveTaskProps) {
  const { task, agents = [] } = page;
  const commands = useTaskCommands(task);
  const files = useFolderFiles({ of: "task", id: task.card.id });
  const ids = agentsIn(task);
  const live = useAgentNames(ids);
  const names = live.status === "loading" ? undefined : live.data;
  const fleet = new Map(agents.map((agent) => [agent.id, agent]));
  const isUnnamed = ids.some((id) => agentOf(id, { fleet, names }) === undefined);
  if (isUnnamed && live.status === "loading") return <Skeleton label="Loading the task" />;
  return (
    <TaskPage {...page} names={names} files={files} commands={isStale ? undefined : commands}>
      {children}
      {isUnnamed && live.status === "error" && (
        <ErrorState message={`Couldn't read the agents' names: ${live.error.message}`} />
      )}
    </TaskPage>
  );
}
