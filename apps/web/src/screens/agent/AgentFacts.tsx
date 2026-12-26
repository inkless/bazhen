import { Meter } from "@bazhen/web-ui/Meter.tsx";
import type { AgentState, HarnessId } from "@bazhen/protocol/web";
import type { ReactNode } from "react";
import { RouteLink } from "../../shell/router.tsx";
import { taskRoute } from "../../shell/routes.ts";
import { AgentLabel } from "../../subjects/agent-name.tsx";
import { AttachCommand } from "../attach/AttachCommand.tsx";
import { contextTone, since } from "../fleet/line.ts";
import { harnessName, roleName } from "./agent.ts";
import { RenameAgent, type RenameAgentProps } from "./RenameAgent.tsx";

export type AgentFactsProps = {
  agent: {
    /** What it was named; empty for one with no name. */
    name: string;
    /** What a screen calls it. */
    label: string;
    state: AgentState;
    harness: HarnessId;
    /** The launcher in `config.toml` it was started through; null for none. */
    launcher: string | null;
    /** Null until its harness reports one. */
    model: string | null;
    /** The key of the role it was started in; null for none. */
    role: string | null;
    /** The agent that launched it, or null when the person did. */
    startedBy: { id: string; label: string } | null;
    /** The tasks it holds. */
    tasks: readonly { taskId: string; shortId: string | null; title: string }[];
    contextUsedPercent: number | null;
    lastStartedAt: string | null;
    cwd: string;
    /** Opens its terminal in the person's own terminal window; null when it can't be attached to. */
    attachCommand: string | null;
  };
  /** The clock how long it has run is counted to. */
  now: number;
  /** Left out for an agent that can't be renamed, as one that has ended. */
  onRename?: RenameAgentProps["onRename"] | undefined;
};

function Fact({ name, children }: { name: string; children: ReactNode }) {
  return (
    <>
      <dt>{name}</dt>
      <dd>{children}</dd>
    </>
  );
}

/** What there is to know of an agent, a line each. What it hasn't reported has no line. */
export function AgentFacts({ agent, now, onRename }: AgentFactsProps) {
  const { startedBy, contextUsedPercent: context, lastStartedAt } = agent;
  const harness = [agent.launcher, harnessName(agent.harness), agent.model];
  return (
    <dl className="agent-facts">
      <Fact name="Name">
        {onRename === undefined ? (
          <span className="agent-name-shown">
            <AgentLabel label={agent.label} />
          </span>
        ) : (
          <RenameAgent
            name={agent.name}
            called={agent.label}
            harness={agent.harness}
            onRename={onRename}
          />
        )}
      </Fact>
      {agent.tasks.map((task) => (
        <Fact key={task.taskId} name="Task">
          <RouteLink to={taskRoute(task.taskId, task.shortId)} className="agent-link">
            {task.shortId !== null && (
              <>
                <span className="agent-task-id">{task.shortId}</span>{" "}
              </>
            )}
            {task.title}
          </RouteLink>
        </Fact>
      ))}
      <Fact name="Harness">{harness.filter((part) => part !== null).join(" · ")}</Fact>
      <Fact name="Role">{roleName(agent.role)}</Fact>
      <Fact name="Started by">
        {startedBy === null ? (
          "You"
        ) : (
          <RouteLink to={{ name: "agent", id: startedBy.id }} className="agent-link">
            <AgentLabel label={startedBy.label} />
          </RouteLink>
        )}
      </Fact>
      {context !== null && (
        <Fact name="Context">
          <Meter value={context} tone={contextTone(context)} label="Context used" />
        </Fact>
      )}
      {context === null && agent.launcher !== null && (
        <Fact name="Context">Not reported through a launcher</Fact>
      )}
      {agent.state === "running" && lastStartedAt !== null && (
        <Fact name="Running">{since(lastStartedAt, now)}</Fact>
      )}
      <Fact name="Directory">
        <span className="agent-cwd">{agent.cwd}</span>
      </Fact>
      {agent.attachCommand !== null && (
        <Fact name="Attach">
          <AttachCommand command={agent.attachCommand} />
        </Fact>
      )}
    </dl>
  );
}
