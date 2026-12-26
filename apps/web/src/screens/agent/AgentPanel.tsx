import { ErrorState } from "@bazhen/web-ui/ErrorState.tsx";
import { Skeleton } from "@bazhen/web-ui/Skeleton.tsx";
import { useHost } from "../../host/hooks.ts";
import { PageMessage } from "../../shell/PageMessage.tsx";
import { useProjectName } from "../../shell/project.tsx";
import { useAgentMail } from "../../subjects/agent-mail.ts";
import { agentLabel } from "../../subjects/agent-name.tsx";
import { type ShellRow, useAgent } from "../../subjects/agent.ts";
import { useTasksHeld } from "../../subjects/fleet.ts";
import { useLaunchers } from "../../subjects/launchers.ts";
import { roleOf } from "../../subjects/roles.ts";
import { ended } from "../fleet/line.ts";
import { useClock } from "../live.ts";
import { contextOf } from "./context.ts";
import { AgentDetails } from "./AgentDetails.tsx";
import { type ReadAgent, isMissing } from "./agent.ts";
import type { LinkedShell } from "./CloseAgent.tsx";
import { useAgentCommands } from "./commands.ts";
import { failureOf } from "../needs-you/NeedRowView.tsx";

/** How often how long it has run moves on. */
const TICK_MS = 30_000;

/** A shell as the close names it: by its name, or by the label of one that was given none. */
const linkedShell = ({ id, name, label, state, foreground }: ShellRow): LinkedShell => ({
  id,
  state,
  program: foreground?.command ?? null,
  label: name === null || name === "" ? label : name,
});

/** Details for the agent of `id`, live. `now` pins the clock its times are counted to. */
export function AgentPanel({ id, now }: { id: string; now?: number }) {
  const live = useAgent(id);
  if (live.status === "loading") return <Skeleton label="Loading the agent's details" />;
  const card = live.data?.card ?? null;
  if (live.data === undefined || card === null) return <PageMessage title="No details to show." />;
  const problem = live.status === "error" ? live.error : null;
  return (
    <>
      {problem !== null && <ErrorState message={problem.message} />}
      <Panel
        agent={{ ...live.data, card }}
        now={now}
        gone={problem !== null && isMissing(problem.code)}
      />
    </>
  );
}

type PanelProps = {
  agent: ReadAgent;
  now: number | undefined;
  /** The daemon has it no more, so nothing can be asked of it. */
  gone: boolean;
};

function Panel({ agent, now, gone }: PanelProps) {
  const { card, live, shells, shellCount } = agent;
  const clock = useClock(TICK_MS, now);
  const projectNameOf = useProjectName();
  const { launchedBy, launchedByLabel, generation } = card;
  const { read, readAgain } = useLaunchers(card.launcher !== null, generation);
  const { onRename, ...commands } = useAgentCommands(card, shells, readAgain);
  const { error, isReading, ...mail } = useAgentMail(agent, gone, useHost());
  const tasks = useTasksHeld(card.id);
  const unread = isReading && gone ? "it no longer exists" : null;
  const listed = read.status === "ready" ? read.launchers : [];
  return (
    <AgentDetails
      agent={{
        name: card.name,
        label: agentLabel(card, false),
        state: card.state,
        harness: card.harness,
        launcher: card.launcher,
        model: live?.usage?.model ?? card.model,
        role: roleOf(card),
        startedBy:
          launchedBy === null
            ? null
            : { id: launchedBy, label: launchedByLabel ?? "Another agent" },
        tasks,
        project: projectNameOf(card.project),
        context: contextOf(card, live?.usage),
        lastStartedAt: card.lastStartedAt,
        cwd: card.cwd,
        attachCommand: gone ? null : card.attachCommand,
      }}
      now={clock}
      onRename={gone || ended(card.state) ? undefined : onRename}
      shells={shells.filter(({ state }) => state !== "closing").map(linkedShell)}
      unlisted={Math.max(0, (shellCount ?? 0) - shells.length)}
      // Every command names the generation it was seen at, so none can be sent without one.
      commands={gone || generation === null ? [] : card.commands}
      launcher={listed.find(({ name }) => name === card.launcher) ?? null}
      isReadingLauncher={card.launcher !== null && read.status === "reading"}
      launcherUnread={read.status === "failed" ? failureOf(read.error) : null}
      resumable={card.resumable}
      mail={{
        ...mail,
        isReading: isReading && !gone,
        unread: error === null ? unread : failureOf(error),
      }}
      {...commands}
    />
  );
}
