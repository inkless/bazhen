import { AgentActions, type AgentActionsProps } from "./AgentActions.tsx";
import { AgentFacts, type AgentFactsProps } from "./AgentFacts.tsx";
import { AgentMessages, type AgentMessagesProps } from "./AgentMessages.tsx";
import "./agent.css";

export type AgentDetailsProps = AgentFactsProps &
  Omit<AgentActionsProps, "agent"> & { mail: Omit<AgentMessagesProps, "now"> };

/** What fills Details for an agent: its facts, what can be done with it, and its messages. */
export function AgentDetails({
  agent,
  now,
  onRename,
  onSetNotes,
  onPin,
  mail,
  ...actions
}: AgentDetailsProps) {
  return (
    <div className="agent-details">
      <section className="agent-section">
        <h3 className="agent-section-title">Agent</h3>
        <AgentFacts
          agent={agent}
          now={now}
          onRename={onRename}
          onSetNotes={onSetNotes}
          onPin={onPin}
        />
        <AgentActions agent={agent} {...actions} />
      </section>
      <AgentMessages {...mail} now={now} />
    </div>
  );
}
