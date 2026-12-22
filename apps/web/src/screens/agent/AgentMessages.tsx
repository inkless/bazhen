import { Icon } from "@bazhen/web-ui/Icon.tsx";
import { useId, useState } from "react";
import { since } from "../fleet/line.ts";

/** One message between this agent and another, as Bazhen saw it pass. */
export type AgentMessageRow = {
  id: string;
  direction: "sent" | "received";
  otherLabel: string;
  summary: string;
  at: string;
  /** Whether the harness it was for took it. */
  accepted: boolean;
};

export type AgentMessagesProps = {
  /** The latest, newest first. */
  messages: readonly AgentMessageRow[];
  /** How many there are in all. */
  count: number;
  now: number;
};

/** What the agent and others sent each other, folded under how many and how lately. */
export function AgentMessages({ messages, count, now }: AgentMessagesProps) {
  const [open, setOpen] = useState(false);
  const id = useId();
  const last = messages[0] === undefined ? "" : since(messages[0].at, now);
  const counted = count === 0 ? "none" : String(count);
  const summary = last === "" ? counted : `${counted} · last ${last}`;
  return (
    <section className="agent-messages">
      <h3>
        <button
          type="button"
          className="agent-messages-toggle"
          aria-expanded={open}
          aria-controls={open ? id : undefined}
          onClick={() => setOpen(!open)}
        >
          <Icon name={open ? "chevron-down" : "chevron-right"} size="sm" />
          <span className="agent-section-title">Agent messages</span> <span>{summary}</span>
        </button>
      </h3>
      {open && (
        <div id={id} className="agent-messages-body">
          <p className="agent-note">
            What agents send each other through Bazhen. To talk to this agent, type in its terminal.
          </p>
          {messages.length === 0 ? (
            <p>{count === 0 ? "None yet." : "None of them can be shown."}</p>
          ) : (
            <ul>
              {messages.map((message) => {
                const passed = since(message.at, now);
                return (
                  <li key={message.id}>
                    <span className="agent-message-head">
                      <span className="agent-message-who">
                        {`${message.direction === "sent" ? "To" : "From"} ${message.otherLabel}`}
                      </span>
                      {passed !== "" && <span>{passed}</span>}
                      {!message.accepted && (
                        <span className="agent-message-refused" data-tone="caution">
                          Not accepted
                        </span>
                      )}
                    </span>
                    <span>{message.summary}</span>
                  </li>
                );
              })}
            </ul>
          )}
        </div>
      )}
    </section>
  );
}
