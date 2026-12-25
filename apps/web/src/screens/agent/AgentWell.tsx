import type { ReactNode } from "react";
import type { TuiTheme } from "@bazhen/protocol/web";
import { atName, saidAgent } from "../../subjects/agent-name.tsx";
import { Terminal } from "../../terminal/Terminal.tsx";
import { AgentHead, type AgentHeadProps } from "./AgentHead.tsx";
import { noTerminalYet, withoutTerminal } from "./agent.ts";
import "./agent.css";

export type AgentWellProps = Pick<AgentHeadProps, "agent" | "action"> & {
  theme: TuiTheme;
  /** The terminal to open, or null for an agent with none to open now. */
  terminal: { id: string; generation: number } | null;
};

/** An agent's head over its live terminal, or over why there is none to show. */
export function AgentWell({ agent, action, theme, terminal }: AgentWellProps) {
  const never = withoutTerminal(agent.state);
  const without = never ?? noTerminalYet(agent);
  const head = (driven: ReactNode) => <AgentHead agent={agent} driven={driven} action={action} />;
  if (terminal !== null && never === null) {
    return (
      <Terminal
        terminalId={terminal.id}
        generation={terminal.generation}
        kind="agent"
        theme={theme}
        label={saidAgent(atName(agent.name))}
        head={head}
      />
    );
  }
  return (
    <div className="agent-well" data-terminal={theme}>
      <AgentHead agent={agent} action={action} />
      <div className="agent-well-body">
        <p className="agent-well-title">{without.title}</p>
        <p className="agent-well-next">{without.next}</p>
      </div>
    </div>
  );
}
