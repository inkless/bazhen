import { Lamp } from "@bazhen/web-ui/Lamp.tsx";
import type { ReactNode } from "react";
import { lampOf } from "../fleet/line.ts";
import { type AgentSummary, subtitleOf } from "./agent.ts";
import "./agent.css";

export type AgentHeadProps = {
  agent: AgentSummary;
  /** Which other view drives the terminal, as the terminal says it; nothing when this one does. */
  driven?: ReactNode;
};

/**
 * The strip over an agent's terminal: its lamp, its name, and where and as what it works, cut to
 * one line. It takes the terminal's colours, so it is drawn inside the terminal's `data-terminal`.
 */
export function AgentHead({ agent, driven = null }: AgentHeadProps) {
  const { lamp, word } = lampOf(agent);
  const subtitle = subtitleOf(agent);
  return (
    <header className="agent-head">
      <Lamp state={lamp} />
      <h1 className="agent-head-name">
        {agent.name}
        <span className="visually-hidden">{`, ${word}`}</span>
      </h1>
      <p className="agent-head-sub" title={subtitle}>
        {subtitle}
      </p>
      {driven !== null && <span className="agent-head-driven">{driven}</span>}
    </header>
  );
}
