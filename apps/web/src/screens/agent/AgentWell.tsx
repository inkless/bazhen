import type { ReactNode } from "react";
import { createPortal } from "react-dom";
import type { AgentState, TuiTheme } from "@bazhen/protocol/web";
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

/** A closed agent can still have its terminal's id and generation. */
export function terminalToDraw(state: AgentState, terminal: AgentWellProps["terminal"]) {
  return withoutTerminal(state) === null ? terminal : null;
}

/** An agent's live terminal, or why there is none to show, under its head if that is its own. */
export function AgentWell({ agent, theme, terminal, drivenAt }: AgentWellProps) {
  const head = (driven: ReactNode) => {
    if (drivenAt === undefined) return <AgentHead agent={agent} driven={driven} />;
    return drivenAt && createPortal(driven, drivenAt);
  };
  const shown = terminalToDraw(agent.state, terminal);
  if (shown !== null) {
    return (
      <Terminal
        terminalId={shown.id}
        generation={shown.generation}
        kind="agent"
        theme={theme}
        label={saidAgent(agent.label)}
        head={head}
      />
    );
  }
  const without = withoutTerminal(agent.state) ?? noTerminalYet(agent);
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
