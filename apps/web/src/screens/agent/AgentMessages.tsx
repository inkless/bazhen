import { Icon } from "@bazhen/web-ui/Icon.tsx";
import { useId, useState } from "react";
import { useHost } from "../../host/hooks.ts";
import { type AgentMail, type MailTrouble, useObservedText } from "../../subjects/agent-mail.ts";
import { AgentLabel } from "../../subjects/agent-name.tsx";
import { since } from "../fleet/line.ts";
import { failureOf } from "../needs-you/NeedRowView.tsx";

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

/** Someone else's words as they wrote them, line by line: as text, never as markup. */
const Words = ({ text }: { text: string }) => <p className="agent-message-words">{text.trim()}</p>;

/** All of a message of SendMessage's, under what its sender summed it up as if that says more. */
function Observed({ id, summary }: { id: string; summary: string }) {
  const read = useObservedText(id, useHost().onShown);
  if (read.status !== "ready") {
    return (
      <>
        <Words text={summary} />
        <p className="agent-note">
          {read.status === "reading"
            ? "Reading all of it…"
            : `Couldn't read all of it: ${failureOf(read.error)}`}
        </p>
      </>
    );
  }
  const { text, cut } = read.answer;
  return (
    <>
      {!text.trim().startsWith(summary) && <p className="agent-message-summary">{summary}</p>}
      <Words text={text} />
      {cut && <p className="agent-note">The end is missing: it was longer than Bazhen keeps.</p>}
    </>
  );
}

/** One message on a line, which opens in place to all it says. */
function Message({ message, now }: { message: AgentMail; now: number }) {
  const [open, setOpen] = useState(false);
  const id = useId();
  const { summary, text, via, trouble } = message;
  const passed = since(message.at, now);
  return (
    <li>
      <button
        type="button"
        className="agent-message-toggle"
        aria-expanded={open}
        aria-controls={open ? id : undefined}
        onClick={() => setOpen(!open)}
      >
        <Icon name={open ? "chevron-down" : "chevron-right"} size="sm" />
        <span className="agent-message-line">
          <span className="agent-message-head">
            <span className="agent-message-who">{who(message)}</span>
            {passed !== "" && <span>{passed}</span>}
            {via !== null && <span className="agent-message-via">{via}</span>}
            {trouble !== null && (
              <span
                className="agent-message-trouble"
                data-tone={trouble === "waiting" ? undefined : "caution"}
              >
                {TROUBLE[trouble]}
              </span>
            )}
          </span>{" "}
          {!open && <span className="agent-message-text">{summary}</span>}
        </span>
      </button>
      {open && (
        <div id={id} className="agent-message-whole">
          {text === null ? <Observed id={message.id} summary={summary} /> : <Words text={text} />}
        </div>
      )}
    </li>
  );
}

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
              {messages.map((message) => (
                <Message key={message.id} message={message} now={now} />
              ))}
            </ul>
          )}
        </div>
      )}
    </section>
  );
}
