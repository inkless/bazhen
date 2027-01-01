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

/** Why the daemon didn't take the send, or null for any other. */
export function failedWords(send: Send | null): ReactNode {
  return send?.status === "refused" ? send.why : null;
}

export const commentsWord = (count: number): string =>
  count === 1 ? "1 comment" : `${count} comments`;

const CLOCK: Intl.DateTimeFormatOptions = { timeStyle: "short" };

/** "3 comments sent at 10:05", as this device writes a time. */
export const sentWords = ({ count, at }: { readonly count: number; readonly at: number }) =>
  `${commentsWord(count)} sent at ${new Intl.DateTimeFormat(undefined, CLOCK).format(at)}`;
