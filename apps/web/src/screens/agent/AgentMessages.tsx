import { Button } from "@bazhen/web-ui/Button.tsx";
import { Icon } from "@bazhen/web-ui/Icon.tsx";
import { useId, useState } from "react";
import { useHost } from "../../host/hooks.ts";
import { Addressed } from "../../shell/Addressed.tsx";
import {
  type AgentMail,
  type AgentMessages as Read,
  type MailTrouble,
  useObservedText,
} from "../../subjects/agent-mail.ts";
import { AgentLabel } from "../../subjects/agent-name.tsx";
import { since } from "../fleet/line.ts";
import { failureOf } from "../needs-you/NeedRowView.tsx";

export type AgentMessagesProps = Omit<Read, "failed"> & {
  /** Why the latest couldn't be read, or null. */
  unread: string | null;
  now: number;
};

const TROUBLE = {
  refused: "Not accepted",
  undelivered: "Not delivered",
  waiting: "Waiting",
  "waits-here": "Waits here",
  "unread-there": "Arrived, not read yet",
} as const satisfies Record<MailTrouble, string>;

/** Those that only take a while, and need nobody. */
const PASSES: ReadonlySet<MailTrouble> = new Set(["waiting", "waits-here", "unread-there"]);

const UNTAKEN = {
  bad_message: "The Bazhen there couldn't read it.",
  no_agent: "No open agent there goes by that name.",
  agent_gone: "That agent ended before it read it.",
  no_mail: "That agent takes no messages.",
  other: "The Bazhen there didn't take it.",
  disconnected:
    "That computer was disconnected or forgotten while it waited here, so it may not have arrived.",
  removed:
    "That computer was taken out of config.toml while it waited here, so it may not have arrived.",
  replaced:
    "Another Bazhen was accepted in that computer's place while it waited here, so it may not have arrived.",
} as const satisfies Record<NonNullable<AgentMail["untaken"]>, string>;

const who = ({ direction, otherLabel }: AgentMail) => {
  if (direction === "to-itself") return "Note to itself";
  return (
    <>
      {direction === "sent" ? "To" : "From"} <AgentLabel label={otherLabel} />
    </>
  );
};

/** Someone else's words as they wrote them, line by line: as text with links, never as markup. */
const Words = ({ text, isCut = false }: { text: string; isCut?: boolean }) => (
  <p className="agent-message-words">
    <Addressed text={text.trim()} isCut={isCut} />
  </p>
);

/** All of a message of SendMessage's, under what its sender summed it up as if that says more. */
function Observed({ id, summary }: { id: string; summary: string }) {
  const read = useObservedText(id, useHost().onShown);
  if (read.status !== "ready") {
    return (
      <>
        <Words text={summary} isCut />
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
      <Words text={text} isCut={cut} />
      {cut && <p className="agent-note">The end is missing: it was longer than Bazhen keeps.</p>}
    </>
  );
}

/** One message on a line, which opens in place to all it says. */
function Message({ message, now }: { message: AgentMail; now: number }) {
  const [open, setOpen] = useState(false);
  const id = useId();
  const { summary, text, via, trouble, untaken } = message;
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
                data-tone={PASSES.has(trouble) ? undefined : "caution"}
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
          {untaken !== null && <p className="agent-note">{UNTAKEN[untaken]}</p>}
        </div>
      )}
    </li>
  );
}

/** How many of them are shown, and what reads the next. */
function Older({ shown, count, older, onOlder }: { shown: number } & OlderProps) {
  return (
    <div className="agent-messages-older">
      <span role={typeof older === "object" ? "alert" : undefined}>
        {typeof older === "object"
          ? `Couldn't read older ones: ${older.why}.`
          : `The newest ${shown} of ${count}.`}
      </span>
      <Button size="sm" onPress={onOlder}>
        {older === "reading" ? "Reading…" : "Show more"}
      </Button>
    </div>
  );
}

type OlderProps = Pick<AgentMessagesProps, "count" | "older" | "onOlder">;

/** What the agent, others and the person sent each other, folded under how many and how lately. */
export function AgentMessages({
  messages,
  count,
  older,
  onOlder,
  isReading,
  unread,
  now,
}: AgentMessagesProps) {
  const [open, setOpen] = useState(false);
  const id = useId();
  const last = messages[0] === undefined ? "" : since(messages[0].at, now);
  const isAtLeast = unread !== null;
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
          {isReading && <p>Reading them…</p>}
          {unread !== null && <p>{`Couldn't read the latest messages: ${unread}`}</p>}
          {messages.length === 0 ? (
            !isReading && unread === null && <p>None yet.</p>
          ) : (
            <ul>
              {messages.map((message) => (
                <Message key={message.id} message={message} now={now} />
              ))}
            </ul>
          )}
          {older !== "none" && (
            <Older shown={messages.length} count={count} older={older} onOlder={onOlder} />
          )}
        </div>
      )}
    </section>
  );
}
