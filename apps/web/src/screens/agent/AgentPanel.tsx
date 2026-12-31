import { ErrorState } from "@bazhen/web-ui/ErrorState.tsx";
import { Skeleton } from "@bazhen/web-ui/Skeleton.tsx";
import { useState } from "react";
import { useHost } from "../../host/hooks.ts";
import { LeaveDetails } from "../../shell/frame.ts";
import { useProjectName } from "../../shell/project.tsx";
import { useAgentMail } from "../../subjects/agent-mail.ts";
import { agentLabel } from "../../subjects/agent-name.tsx";
import { type ShellRow, useAgent } from "../../subjects/agent.ts";
import { type TasksOf, useFleet, useTasksOf } from "../../subjects/fleet.ts";
import { useLaunchers } from "../../subjects/launchers.ts";
import { useNotesFolder } from "../../subjects/notes-folder.ts";
import { type FolderFiles, isDrawable, type Read, useFolder } from "../../subjects/task-files.ts";
import { presetOf } from "../../subjects/presets.ts";
import { useAgentTold } from "../../subjects/start-texts.ts";
import { ended } from "../fleet/line.ts";
import { AgentNeeds } from "../needs-you/AgentNeeds.tsx";
import { useClock, useTogether } from "../live.ts";
import { contextOf } from "./context.ts";
import { AgentDetails } from "./AgentDetails.tsx";
import { AgentTask } from "./AgentTask.tsx";
import { FilesInPlace, useOpenFile } from "./FilesInPlace.tsx";
import { OwnFiles } from "./LatestFiles.tsx";
import {
  LOADING,
  MOST_MS,
  type ReadAgent,
  awayFrom,
  effortOf,
  isMissing,
  waitsOn,
} from "./agent.ts";
import type { LinkedShell } from "./CloseAgent.tsx";
import { useAgentCommands } from "./commands.ts";
import { useSetNotes } from "./notes-request.ts";
import { usePinAgent } from "../../shell/pin-agent.ts";
import type { SizeClass } from "../../shell/Shell.tsx";
import { failureOf } from "../../subjects/refusal.ts";

/** How often how long it has run moves on. */
const TICK_MS = 30_000;

/** A shell as the close names it: by its name, or by the label of one that was given none. */
const linkedShell = ({ id, name, label, state, foreground }: ShellRow): LinkedShell => ({
  id,
  state,
  program: foreground?.command ?? null,
  label: name === null || name === "" ? label : name,
});

export type AgentPanelProps = {
  id: string;
  /** The window's. */
  size: SizeClass;
  /** Pins the clock its times are counted to. */
  now?: number;
};

/** Details for the agent of `id`, live. */
export function AgentPanel({ id, size, now }: AgentPanelProps) {
  const live = useAgent(id);
  const tasks = useTasksOf(id);
  // Asked for beside the agent, not after it, as Details wait for the files too.
  const own = useFolder({ of: "agent", id });
  const isFileOpen = useOpenFile(id) !== undefined;
  const clock = useClock(TICK_MS, now);
  // Waited for together, so the agent's own part isn't drawn first and then pushed down.
  if (live.status === "loading" || tasks.status === "loading") return <Skeleton label={LOADING} />;
  const card = live.data?.card ?? null;
  if (live.data === undefined || card === null) return <LeaveDetails />;
  const problem = live.status === "error" ? live.error : null;
  return (
    <>
      {problem !== null && <ErrorState message={`Couldn't read the agent: ${problem.message}`} />}
      {/* Over the task and not in it, as an agent given another keeps what is typed to it. */}
      <AgentNeeds id={id} now={clock} isShown={!isFileOpen} />
      <Panel
        agent={{ ...live.data, card }}
        tasks={tasks.data ?? NO_TASKS}
        own={own}
        size={size}
        clock={clock}
        gone={problem !== null && isMissing(problem.code)}
      />
    </>
  );
}

const NO_TASKS: TasksOf = { held: [], last: null };

type PanelProps = {
  agent: ReadAgent;
  tasks: TasksOf;
  /** The files in its own folder. */
  own: { files: Read<FolderFiles>; readAgain: () => void };
  size: SizeClass;
  /** What its times are counted to. */
  clock: number;
  /** The daemon has it no more, so nothing can be asked of it. */
  gone: boolean;
};

function Panel({ agent, tasks: { held, last }, own: ownFolder, size, clock, gone }: PanelProps) {
  const { card, live, shells, shellCount } = agent;
  const projectNameOf = useProjectName();
  const fleet = useFleet();
  const listedAs =
    fleet.status === "loading" ? undefined : fleet.data?.agents.find(({ id }) => id === card.id);
  const pin = usePinAgent();
  const { launchedBy, launchedByLabel, generation } = card;
  const { read, readAgain } = useLaunchers(card.launcher !== null, generation);
  const { onRename, ...commands } = useAgentCommands(card, shells, readAgain);
  const host = useHost();
  const { failed, isReading, ...mail } = useAgentMail(agent, gone, host);
  const told = useAgentTold(card.id, host.onShown, generation);
  const folder = { of: "agent", id: card.id } as const;
  const { files, readAgain: listAgain } = ownFolder;
  const { notes, set } = useNotesFolder(card.id);
  const setNotes = useSetNotes(agentLabel(card, false), set, listAgain);
  const isEmpty = files.status === "ready" && files.data.files.length === 0 && !files.data.more;
  const own = { folder, name: agentLabel(card, false), files, readAgain: listAgain };
  const newest = held.at(-1);
  const shown = newest ?? last;
  /** The task Details opened with: they are drawn already when it is given another. */
  const [first] = useState(shown?.taskId);
  const isDrawn = useTogether(isDrawable(files), MOST_MS);
  const unread = isReading && gone ? "it no longer exists" : null;
  const listed = read.status === "ready" ? read.launchers : [];
  const details = (
    <AgentDetails
      agent={{
        id: card.id,
        name: card.name,
        label: agentLabel(card, false),
        pinned: listedAs?.pinned,
        state: card.state,
        harness: card.harness,
        launcher: card.launcher,
        model: live?.usage?.model ?? card.model,
        effort: effortOf(card, live?.usage),
        preset: presetOf(card),
        told: told.read,
        startedBy:
          launchedBy === null
            ? null
            : { id: launchedBy, label: launchedByLabel ?? "Another agent" },
        waitsOn: waitsOn(live?.activity),
        tasks: held.filter((task) => task !== newest),
        project: projectNameOf(card.project),
        notes: notes === null ? null : { ...notes, isEmpty },
        context: contextOf(card, live?.usage),
        tokensHeld: live?.usage?.contextUsedTokens ?? null,
        lastStartedAt: card.lastStartedAt,
        cwd: card.cwd,
        remote: card.remote,
        away: awayFrom(card, live?.activity),
        attachCommand: gone ? null : card.attachCommand,
      }}
      now={clock}
      onRename={gone || ended(card.state) ? undefined : onRename}
      onSetNotes={gone || ended(card.state) || card.remote !== null ? undefined : setNotes}
      onPin={(pinned) => pin(card.id, agentLabel(card, false), pinned)}
      shells={shells.filter(({ state }) => state !== "closing").map(linkedShell)}
      unlisted={Math.max(0, (shellCount ?? 0) - shells.length)}
      // Every command names the generation it was seen at, so none can be sent without one.
      commands={gone || generation === null ? [] : card.commands}
      activity={live?.activity?.value ?? null}
      background={live?.background ?? null}
      launcher={listed.find(({ name }) => name === card.launcher) ?? null}
      onReadLauncher={readAgain}
      isReadingLauncher={card.launcher !== null && read.status === "reading"}
      launcherUnread={read.status === "failed" ? failureOf(read.error) : null}
      resumable={card.resumable}
      isRemote={card.remote !== null}
      mail={{
        ...mail,
        isReading: isReading && !gone,
        unread: failed ?? unread,
      }}
      {...commands}
    />
  );
  const ownFiles = (title: string) => (
    <OwnFiles title={title} folder={folder} read={files} readAgain={listAgain} now={clock} />
  );
  if (shown === null) {
    if (!isDrawn) return <Skeleton label={LOADING} />;
    return (
      <FilesInPlace agentId={card.id} folders={[own]} size={size} now={clock}>
        {ownFiles("Files")}
        {details}
      </FilesInPlace>
    );
  }
  return (
    <AgentTask
      key={shown.taskId}
      agentId={card.id}
      held={shown}
      isOn={shown === newest}
      size={size}
      now={clock}
      own={own}
      isAdded={shown.taskId !== first}
    >
      {ownFiles("Its own files")}
      {details}
    </AgentTask>
  );
}
