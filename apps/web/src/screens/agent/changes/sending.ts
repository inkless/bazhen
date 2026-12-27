import type { ClaudeTerminal } from "../../../terminal/say-to-claude.ts";
import { promptDrawn, sayToClaude } from "../../../terminal/say-to-claude.ts";
import { useStreams } from "../../../terminal/streams.ts";
import { shownSession } from "../../../terminal/view.ts";
import { type ReactNode, useEffect, useMemo, useRef } from "react";
import { useToast } from "../../../shell/toasts.tsx";
import type { AgentChangesResponse } from "../../../subjects/changes.ts";
import type { Comment, CommentActions, CommentDraft } from "../../../subjects/comments.ts";
import { refusalOf } from "../../../subjects/refusal.ts";
import { type Send, useSend } from "../../../subjects/sends.ts";
import type { AgentSummary } from "../agent.ts";
import { diffLines, found } from "./diff-lines.ts";
import { type Sent, messageOf, wholeOf } from "./message.ts";
import { failedWords, whyOff } from "./send-words.tsx";
import { sendComments } from "./send.ts";

/** The agent that is sent to, and how it is reached. */
export interface SentTo {
  readonly agentId: string;
  readonly agent: Pick<AgentSummary, "label" | "harness" | "state" | "activity">;
  /** Its terminal, or null where there is none to open. */
  readonly terminalId: string | null;
  /** Brings its terminal forward and gives it the keyboard. */
  readonly onTerminal: () => void;
}

/** What there is to send. */
interface Gathered {
  readonly comments: readonly Comment[];
  readonly draft: CommentDraft | null;
  readonly data: AgentChangesResponse | null;
}

/** The comments as they are counted: one that is being changed has the words in the field. */
function counted({ comments, draft }: Gathered): readonly Comment[] {
  if (draft === null || draft.text.trim() === "") return comments;
  const { at, text, editing } = draft;
  return comments.map((one) => (one.id === editing ? { ...one, at, text } : one));
}

const nameOf = (folder: string) => folder.slice(folder.lastIndexOf("/") + 1);

/** `comments` with where their lines are now, and their repositories' names if there are several. */
export function sentOf(
  comments: readonly Comment[],
  data: AgentChangesResponse | null,
): readonly Sent[] {
  const repositories = new Map(data?.repositories.map((one) => [one.folder, one]));
  const folders = new Set([...repositories.keys(), ...comments.map(({ at }) => at.repository)]);
  return comments.map(({ at, text }) => {
    const repository = repositories.get(at.repository);
    const file = repository?.files.find(({ path }) => path === at.path);
    const lines = diffLines(file?.text ?? "");
    const span = found(lines, at);
    const [first, last] = [lines[span?.from ?? -1], lines[span?.to ?? -1]];
    return {
      at,
      text,
      lines: first === undefined || last === undefined ? at : { first, last },
      repository: folders.size > 1 ? (repository?.name ?? nameOf(at.repository)) : null,
    };
  });
}

/** Why the daemon didn't take it, or that it may have, where no answer came. */
function whyNot(error: unknown): string {
  const { code, message = "" } = refusalOf(error);
  const what =
    typeof code === "string"
      ? "Your comments weren't sent."
      : "Your comments may not have arrived.";
  return `${what} ${message}`.trim();
}

export interface Sending {
  /** The agent's label. */
  readonly label: string;
  readonly send: Send | null;
  readonly isOff: boolean;
  /** Why it can't be sent now, or what came of the last send; null for nothing to say. */
  readonly why: ReactNode;
  readonly onSend: () => void;
}

/** Sends the comments that are gathered, and says what came of it. */
export function useSending(
  { agentId, agent, terminalId, onTerminal }: SentTo,
  gathered: Gathered,
  { add, take }: Pick<CommentActions, "add" | "take">,
): Sending {
  const streams = useStreams();
  const toast = useToast();
  const { send, act } = useSend(agentId);
  const { comments, draft, data } = gathered;
  const all = counted(gathered);
  const message = useMemo(
    () => messageOf(sentOf(counted({ comments, draft, data }), data)),
    [comments, draft, data],
  );
  /** The agent whose comments are on the page. */
  const shown = useRef<string>(null);
  useEffect(() => {
    shown.current = agentId;
    // "Sent" stays until the changes are next opened.
    if (act.last()?.status === "sent") act.clear();
    return () => {
      shown.current = null;
    };
  }, [agentId, act]);
  const isOver = send?.status === "sent" ? comments.length > 0 : comments.length === 0;
  useEffect(() => {
    if (isOver) act.clear();
  }, [isOver, act]);

  const { label } = agent;
  const off = whyOff(label, agent, wholeOf(message).length);
  const failed = failedWords(label, agent, send);
  const findTerminal = (): ClaudeTerminal | null =>
    terminalId === null ? null : (shownSession(streams, terminalId)?.claude ?? null);
  const onSend = async () => {
    if (draft !== null && draft.editing !== null) add();
    onTerminal();
    await sendComments(
      {
        ...act,
        take,
        whyNot,
        now: Date.now,
        watchTurn: () => act.watchTurn(streams),
        async say(words) {
          const terminal = await promptDrawn(findTerminal, streams);
          return terminal === null ? "unseen" : sayToClaude(terminal, streams, words);
        },
      },
      agent.harness === "claude-code" ? "prompt" : "mail",
      message,
      all,
    );
    // On a phone the terminal is in its place by now, so the bar isn't there to say it.
    const unsaid = shown.current === agentId ? null : failedWords(label, agent, act.last());
    if (unsaid !== null) toast.show(unsaid, { failure: true });
  };
  return {
    label,
    send,
    isOff: off !== null,
    // What may be in its prompt still is to be looked for before all else.
    why: send?.status === "unsure" ? failed : (off ?? failed),
    onSend: () => void onSend(),
  };
}
