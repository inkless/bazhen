import { AgentActions, type AgentActionsProps } from "./AgentActions.tsx";
import { AgentBackground, type AgentBackgroundProps } from "./AgentBackground.tsx";
import { AgentFacts, type AgentFactsProps } from "./AgentFacts.tsx";
import { AgentMessages, type AgentMessagesProps } from "./AgentMessages.tsx";
import "./agent.css";

export type AgentDetailsProps = AgentFactsProps &
  Omit<AgentActionsProps, "agent"> & {
    /** What it has in the background; null for nothing. */
    background: AgentBackgroundProps["background"] | null;
    mail: Omit<AgentMessagesProps, "now">;
  };

/** What fills Details for an agent: what it has in the background, its facts, what can be done with it, and its messages. */
export function AgentDetails({
  agent,
  now,
  onRename,
  onSetNotes,
  onPin,
  launcher,
  onReadLauncher,
  background,
  mail,
  ...actions
}: AgentDetailsProps) {
  return (
    <div className="agent-details">
      {background !== null && (
        <AgentBackground
          key={agent.id}
          agentId={agent.id}
          harness={agent.harness}
          background={background}
          now={now}
        />
      )}
      <section className="agent-section">
        <h3 className="agent-section-title">Agent</h3>
        <AgentFacts
          agent={agent}
          now={now}
          onRename={onRename}
          onSetNotes={onSetNotes}
          onPin={onPin}
          launcher={launcher}
          onReadLauncher={onReadLauncher}
        />
        <AgentActions agent={agent} launcher={launcher} {...actions} />
      </section>
      <AgentMessages {...mail} now={now} />
    </div>
  );
}
