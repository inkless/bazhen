import { useCallback, useMemo, useSyncExternalStore } from "react";
import type { AgentComments, Comment, CommentDraft, LinePlace, Quoted } from "../store/comments.ts";
import { useStores } from "../store/hooks.ts";

export type { AgentComments, Comment, CommentDraft, LinePlace, Quoted };

/** What a person can do to the comments on one agent's changes. */
export interface CommentActions {
  /** Starts a comment on `at`. Words already in the field are kept as a comment. */
  readonly open: (at: Quoted) => void;
  /** Puts the comment being written on other lines. */
  readonly move: (at: Quoted) => void;
  readonly edit: (id: number) => void;
  readonly write: (text: string) => void;
  /** Gathers the comment being written, unless it is blank. */
  readonly add: () => void;
  readonly cancel: () => void;
  readonly remove: (id: number) => void;
  /** Takes out those of `sent` whose words are still as they were sent. */
  readonly take: (sent: readonly Comment[]) => void;
  /** Puts each comment, and the one being written, on the lines that `to` gives for its own. */
  readonly follow: (to: (at: Quoted) => Quoted) => void;
}

/**
 * The comments on the changes of the agent of `agentId`, unsent, whether this device stores them,
 * and what can be done to them.
 */
export function useComments(
  agentId: string,
): AgentComments & { readonly isKept: boolean; readonly act: CommentActions } {
  const { comments } = useStores();
  const read = useCallback(() => comments.of(agentId), [comments, agentId]);
  const kept = useSyncExternalStore(comments.watch, read);
  const isKept = useSyncExternalStore(comments.watch, () => comments.isKept(agentId));
  const act = useMemo(
    (): CommentActions => ({
      open: (at) => comments.open(agentId, at),
      move: (at) => comments.move(agentId, at),
      edit: (id) => comments.edit(agentId, id),
      write: (text) => comments.write(agentId, text),
      add: () => comments.add(agentId),
      cancel: () => comments.cancel(agentId),
      remove: (id) => comments.remove(agentId, id),
      take: (sent) => comments.take(agentId, sent),
      follow: (to) => comments.follow(agentId, to),
    }),
    [comments, agentId],
  );
  return { ...kept, isKept, act };
}
