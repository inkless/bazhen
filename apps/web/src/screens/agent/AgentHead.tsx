import { atName, saidAgent } from "../../subjects/agent-name.tsx";
import { lampOf } from "../fleet/line.ts";
import { TerminalHead, type TerminalHeadProps } from "../terminal-head/TerminalHead.tsx";
import { type AgentSummary, subtitleOf } from "./agent.ts";

export type AgentHeadProps = { agent: AgentSummary } & Pick<TerminalHeadProps, "driven" | "action">;

/** The strip over an agent's terminal: its lamp, its name, and where and as what it works. */
export function AgentHead({ agent, driven = null, action }: AgentHeadProps) {
  const { lamp, word } = lampOf({ ...agent, startPhase: agent.starting?.phase ?? null });
  return (
    <TerminalHead
      lamp={lamp}
      word={word}
      name={atName(agent.name)}
      said={saidAgent(atName(agent.name))}
      subtitle={subtitleOf(agent)}
      driven={driven}
      action={action}
    />
  );
}
