import type { TuiTheme } from "@bazhen/protocol/web";
import { AgentHead, type AgentHeadProps } from "./AgentHead.tsx";
import { withoutTerminal } from "./agent.ts";
import "./agent.css";

export type AgentWellProps = Pick<AgentHeadProps, "agent"> & { theme: TuiTheme };

/** An agent's head over its terminal's place, which says why where there is no terminal to show. */
export function AgentWell({ agent, theme }: AgentWellProps) {
  const without = withoutTerminal(agent.state);
  return (
    <div className="agent-well" data-terminal={theme}>
      <AgentHead agent={agent} />
      <div className="agent-well-body">
        {without !== null && (
          <>
            <p className="agent-well-title">{without.title}</p>
            <p className="agent-well-next">{without.next}</p>
          </>
        )}
      </div>
    </div>
  );
}
