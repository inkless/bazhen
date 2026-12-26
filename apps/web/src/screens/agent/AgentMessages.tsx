import { Icon } from "@bazhen/web-ui/Icon.tsx";
import { useId, useState } from "react";
import type { AgentMail, MailTrouble } from "../../subjects/agent-mail.ts";
import { AgentLabel } from "../../subjects/agent-name.tsx";
import { since } from "../fleet/line.ts";

export type AgentMessagesProps = {
  /** The latest, newest first. */
  messages: readonly AgentMail[];
  /** How many there are in all, or how many at least where there `isMore`. */
  count: number;
  isMore: boolean;
  /** Not all of them are known yet, so none are counted. */
  isReading: boolean;
  /** Why those sent through Bazhen couldn't be read, or null. */
  unread: string | null;
  now: number;
};

const TROUBLE = {
  refused: "Not accepted",
  undelivered: "Not delivered",
  waiting: "Waiting",
} as const satisfies Record<MailTrouble, string>;

const who = ({ direction, otherLabel }: AgentMail) => {
  if (direction === "to-itself") return "Note to itself";
  return (
    <>
      {direction === "sent" ? "To" : "From"} <AgentLabel label={otherLabel} />
    </>
  );
};

/** Why no message is listed, once all that can be read were. */
const whyNone = (count: number, isMore: boolean) => {
  if (count > 0) return "None of them can be shown.";
  return isMore ? "None among its latest messages." : "None yet.";
};

/** What the agent, others and the person sent each other, folded under how many and how lately. */
export function AgentMessages({
  messages,
  count,
  isMore,
  isReading,
  unread,
  now,
}: AgentMessagesProps) {
  const [open, setOpen] = useState(false);
  const id = useId();
  const last = messages[0] === undefined ? "" : since(messages[0].at, now);
  const isAtLeast = isMore || unread !== null;
  const none = isAtLeast ? "" : "none";
  const counted = count === 0 ? none : `${count}${isAtLeast ? "+" : ""}`;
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
          <span className="agent-section-title">Agent messages</span>{" "}
          {!isReading && <span>{summary}</span>}
        </button>
      </h3>
      {open && (
        <div id={id} className="agent-messages-body">
          <p className="agent-note">
            What this agent and others sent each other, and what Bazhen and you sent it. To talk to
            this agent, type in its terminal: that isn't listed.
          </p>
          {isReading && <p>Reading those sent through Bazhen…</p>}
          {unread !== null && (
            <p>{`Couldn't read the latest messages sent through Bazhen: ${unread}`}</p>
          )}
          {messages.length === 0 ? (
            !isReading && unread === null && <p>{whyNone(count, isMore)}</p>
          ) : (
            <ul>
              {messages.map((message) => {
                const passed = since(message.at, now);
                return (
                  <li key={message.id}>
                    <span className="agent-message-head">
                      <span className="agent-message-who">{who(message)}</span>
                      {passed !== "" && <span>{passed}</span>}
                      {message.trouble !== null && (
                        <span
                          className="agent-message-trouble"
                          data-tone={message.trouble === "waiting" ? undefined : "caution"}
                        >
                          {TROUBLE[message.trouble]}
                        </span>
                      )}
                    </span>
                    <span className="agent-message-text">{message.summary}</span>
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
