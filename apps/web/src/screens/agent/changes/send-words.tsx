import type { ReactNode } from "react";
import type { AgentSummary } from "../agent.ts";
import { AgentLabel } from "../../../subjects/agent-name.tsx";
import type { Send } from "../../../subjects/sends.ts";
import { MOST_SENT } from "./message.ts";

/** What of an agent decides whether it can be sent anything. */
export type Doing = Pick<AgentSummary, "state" | "activity">;

const ENDED: ReadonlySet<Doing["state"]> = new Set([
  "exited",
  "lost",
  "closing",
  "closed",
  "failed",
]);

const waits = ({ activity }: Doing) =>
  activity === "waiting_input" || activity === "needs_approval";

/** Why a message of `length` characters can't be sent to the agent labelled `label` now, or null. */
export function whyOff(label: string, doing: Doing, length: number): ReactNode {
  const name = <AgentLabel label={label} />;
  if (ENDED.has(doing.state)) return <>{name} has ended. Your comments stay here.</>;
  if (waits(doing)) return <>{name} waits for your answer in its terminal first</>;
  if (length > MOST_SENT) {
    return "These comments are too long to send at once. Shorten them or take some out.";
  }
  return null;
}

/** What to say of a send that wasn't known to arrive, or null for any other. */
export function failedWords(label: string, doing: Doing, send: Send | null): ReactNode {
  if (send === null || send.status === "sending" || send.status === "sent") return null;
  if (send.status === "refused") return send.why;
  const name = <AgentLabel label={label} />;
  if (send.status === "occupied") {
    return <>{name} has text in its prompt. Send or clear it first.</>;
  }
  if (send.status === "unseen") {
    return <>{name} isn't at its prompt right now, so nothing was sent. Look in its terminal.</>;
  }
  return (
    <>
      {waits(doing) ? (
        <>{name} asked something while this was being sent.</>
      ) : (
        <>This may not have reached {name}.</>
      )}{" "}
      Your comments may still be in its prompt: look there first.
    </>
  );
}

export const commentsWord = (count: number): string =>
  count === 1 ? "1 comment" : `${count} comments`;

const CLOCK: Intl.DateTimeFormatOptions = { timeStyle: "short" };

/** "3 comments sent at 10:05", as this device writes a time. */
export const sentWords = ({ count, at }: { readonly count: number; readonly at: number }) =>
  `${commentsWord(count)} sent at ${new Intl.DateTimeFormat(undefined, CLOCK).format(at)}`;
