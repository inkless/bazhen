import { useMemo, useState } from "react";
import { useFleet } from "../../subjects/fleet.ts";
import { SHELLS_SHOWN, useShells } from "../../subjects/shells.ts";
import { byAge, type NamedFile } from "../../subjects/notebook.ts";
import { useNotebook } from "../../subjects/task-files.ts";
import { type Tasks, useTasks } from "../../subjects/tasks.ts";
import { useAwaitShell } from "../../subjects/dock.ts";
import { useProjectName, useProjects, useSwitchProject } from "../project.tsx";
import { navigate } from "../router.tsx";
import { focusTerminal, inputOf, pressesNow } from "../terminal-focus.ts";
import { GoTo, type GoToProps } from "./GoTo.tsx";
import type { GoToAgent, GoToShell, GoToTask } from "./sources.ts";

const NO_AGENTS: readonly GoToAgent[] = [];
const NO_SHELLS: readonly GoToShell[] = [];
const NO_TASKS: readonly GoToTask[] = [];
const NO_FILES: readonly NamedFile[] = [];

const everyTask = ({ held, available, putOff, finished }: Tasks): readonly GoToTask[] => [
  ...held,
  ...available,
  ...putOff,
  ...finished,
];

export type LiveGoToProps = Omit<
  GoToProps,
  "agents" | "tasks" | "shells" | "files" | "projects" | "onProject" | "onShell"
> & {
  /** Whether a switch of project opens its first agent, as the switcher's does at this size. */
  readonly opensAgent: boolean;
};

/**
 * Go to over the daemon's views and the notebook. It reads nothing until first opened, and holds what
 * it read from then on, so only the first opening waits and a closing one keeps its rows. The notebook
 * is read again at each opening.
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
  const { read, at } = useNotebook(props.isOpen);
  const folders = "data" in read ? read.data?.folders : undefined;
  const files = useMemo(() => folders && byAge(folders, at), [folders, at]);
  const agents = fleet.status === "loading" ? undefined : fleet.data?.agents;
  const open = shells.status === "loading" ? undefined : shells.data?.shells;
  const tasks = work.status === "loading" ? undefined : work.data;
  return (
    <GoTo
      {...props}
      agents={agents?.map((agent) => ({ ...agent, project: nameOf(agent.project) })) ?? NO_AGENTS}
      tasks={tasks === undefined ? NO_TASKS : everyTask(tasks)}
      shells={open ?? NO_SHELLS}
      files={files ?? NO_FILES}
      projects={offered}
      onProject={(id) => {
        const picked = offered.find((one) => one.id === id);
        if (picked !== undefined) switchTo(picked);
      }}
      onShell={(agentId, id) => {
        awaitShell({ agentId, shellId: id, since: pressesNow() });
        navigate({ name: "agent", id: agentId });
        focusTerminal(() => inputOf(id));
      }}
    />
  );
}
