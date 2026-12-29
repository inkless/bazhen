import { use, useState } from "react";
import { useFleet } from "../../subjects/fleet.ts";
import { SHELLS_SHOWN, useShells } from "../../subjects/shells.ts";
import { useNames } from "../../subjects/names.ts";
import { type Tasks, useTasks } from "../../subjects/tasks.ts";
import { useAwaitShell } from "../../subjects/dock.ts";
import { useProjectName, useProjects, useSwitchProject } from "../project.tsx";
import { navigate } from "../router.tsx";
import { focusShell, pressesNow } from "../terminal-focus.ts";
import { GoTo, type GoToProps } from "./GoTo.tsx";
import { SeekContext } from "./seek.ts";
import type { GoToAgent, GoToShell, GoToTask } from "./sources.ts";

const NO_AGENTS: readonly GoToAgent[] = [];
const NO_SHELLS: readonly GoToShell[] = [];
const NO_TASKS: readonly GoToTask[] = [];

const everyTask = ({ held, available, putOff, finished }: Tasks): readonly GoToTask[] => [
  ...held,
  ...available,
  ...putOff,
  ...finished,
];

export type LiveGoToProps = Omit<
  GoToProps,
  | "agents"
  | "tasks"
  | "shells"
  | "names"
  | "onNames"
  | "projects"
  | "onProject"
  | "onShell"
  | "onSeek"
> & {
  /** Whether a switch of project opens its first agent, as the switcher's does at this size. */
  readonly opensAgent: boolean;
};

/**
 * Go to over the daemon's views, and what it finds by its name in the notebook, which it is asked for as
 * something is typed. It reads nothing until first opened, and holds the views from then on, so only the
 * first opening waits and a closing one keeps its rows.
 */
export function LiveGoTo(props: LiveGoToProps) {
  const [opened, setOpened] = useState(props.isOpen);
  if (props.isOpen && !opened) setOpened(true);
  return opened ? <Read {...props} /> : null;
}

function Read({ opensAgent, ...props }: LiveGoToProps) {
  const { projects, all } = useProjects();
  const nameOf = useProjectName();
  const switchTo = useSwitchProject(opensAgent);
  const offered = all === undefined ? projects : [all, ...projects];
  const awaitShell = useAwaitShell();
  const fleet = useFleet();
  const work = useTasks();
  const shells = useShells(SHELLS_SHOWN);
  const [names, askNames] = useNames(props.isOpen);
  const seek = use(SeekContext);
  const agents = fleet.status === "loading" ? undefined : fleet.data?.agents;
  const open = shells.status === "loading" ? undefined : shells.data?.shells;
  const tasks = work.status === "loading" ? undefined : work.data;
  return (
    <GoTo
      {...props}
      agents={agents?.map((agent) => ({ ...agent, project: nameOf(agent.project) })) ?? NO_AGENTS}
      tasks={tasks === undefined ? NO_TASKS : everyTask(tasks)}
      shells={open ?? NO_SHELLS}
      names={names}
      onNames={askNames}
      onSeek={seek}
      projects={offered}
      onProject={(id) => {
        const picked = offered.find((one) => one.id === id);
        if (picked !== undefined) switchTo(picked);
      }}
      onShell={(agentId, id) => {
        awaitShell({ agentId, shellId: id, since: pressesNow() });
        navigate({ name: "agent", id: agentId });
        focusShell(id);
      }}
    />
  );
}
