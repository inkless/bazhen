import { AgentActions, type AgentActionsProps } from "./AgentActions.tsx";
import { AgentFacts, type AgentFactsProps } from "./AgentFacts.tsx";
import { AgentMessages, type AgentMessagesProps } from "./AgentMessages.tsx";
import "./agent.css";

export type AgentDetailsProps = AgentFactsProps &
  Omit<AgentActionsProps, "agent"> &
  Pick<AgentMessagesProps, "messages"> & { messageCount: number };

/** What fills Details for an agent: its facts, what can be done with it, and its messages. */
export function AgentDetails({
  agent,
  now,
  onRename,
  messages,
  messageCount,
  ...actions
}: AgentDetailsProps) {
  return (
    <div className="agent-details">
      <section className="agent-section">
        <h3 className="agent-section-title">Agent</h3>
        <AgentFacts agent={agent} now={now} onRename={onRename} />
        <AgentActions agent={agent} {...actions} />
      </section>
      <AgentMessages messages={messages} count={messageCount} now={now} />
    </div>
  );
}
