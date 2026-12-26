import type { ReactNode } from "react";
import { createPortal } from "react-dom";
import type { TuiTheme } from "@bazhen/protocol/web";
import { saidAgent } from "../../subjects/agent-name.tsx";
import { Terminal } from "../../terminal/Terminal.tsx";
import { AgentHead, type AgentHeadProps } from "./AgentHead.tsx";
import { noTerminalYet, withoutTerminal } from "./agent.ts";
import "./agent.css";

export type AgentWellProps = Pick<AgentHeadProps, "agent"> & {
  theme: TuiTheme;
  /** The terminal to open, or null for an agent with none to open now. */
  terminal: { id: string; generation: number } | null;
  /**
   * Where its terminal says who drives it, in a line drawn elsewhere: null until that is drawn, and
   * absent for a well that draws its own head.
   */
  drivenAt?: HTMLElement | null;
};

/** An agent's live terminal, or why there is none to show, under its head if that is its own. */
export function AgentWell({ agent, theme, terminal, drivenAt }: AgentWellProps) {
  const never = withoutTerminal(agent.state);
  const without = never ?? noTerminalYet(agent);
  const head = (driven: ReactNode) => {
    if (drivenAt === undefined) return <AgentHead agent={agent} driven={driven} />;
    return drivenAt && createPortal(driven, drivenAt);
  };
  if (terminal !== null && never === null) {
    return (
      <Terminal
        terminalId={terminal.id}
        generation={terminal.generation}
        kind="agent"
        theme={theme}
        label={saidAgent(agent.label)}
        head={head}
      />
    );
  }
  return (
    <div className="agent-well" data-terminal={theme}>
      {drivenAt === undefined && <AgentHead agent={agent} />}
      <div className="agent-well-body">
        <p className="agent-well-title">{without.title}</p>
        <p className="agent-well-next">{without.next}</p>
      </div>
    </div>
  );
}
