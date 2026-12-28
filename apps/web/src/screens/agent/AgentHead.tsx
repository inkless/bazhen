import { saidAgent } from "../../subjects/agent-name.tsx";
import { RemoteTag } from "../../subjects/RemoteTag.tsx";
import { lampOf } from "../fleet/line.ts";
import { TerminalHead, type TerminalHeadProps } from "../terminal-head/TerminalHead.tsx";
import { type AgentSummary, subtitleOf } from "./agent.ts";

export type AgentHeadProps = { agent: AgentSummary } & Pick<
  TerminalHeadProps,
  "driven" | "drivenRef" | "action"
>;

/** The line over an agent's terminal: its lamp, its name, and where and as what it works. */
export function AgentHead({ agent, driven = null, drivenRef, action }: AgentHeadProps) {
  const { lamp, word } = lampOf({ ...agent, startPhase: agent.starting?.phase ?? null });
  return (
    <TerminalHead
      lamp={lamp}
      word={word}
      name={agent.label}
      said={saidAgent(agent.label)}
      tag={agent.remote && <RemoteTag />}
      subtitle={subtitleOf(agent)}
      driven={driven}
      drivenRef={drivenRef}
      action={action}
    />
  );
}
