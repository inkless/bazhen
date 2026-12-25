import { useCallback, useEffect, useRef, useState } from "react";
import { useToast } from "../../shell/toasts.tsx";
import { mayBeDone } from "../../subjects/launch.ts";
import { type ReopenAsked, useTaskActions } from "../../subjects/task.ts";
import { failureOf } from "../needs-you/NeedRowView.tsx";
import type { ReadTask } from "./TaskPage.tsx";

/** What the person can do to a task from its page. */
export interface TaskCommands {
  /** One is under way until the page shows what came of it; no other can start before then. */
  readonly isPending: boolean;
  /** Why the last reopening was refused, until the next ask or `forgetRefusal`. */
  readonly refused: string | null;
  readonly forgetRefusal: () => void;
  /** `cascade` when the person was told that the open tasks under it go too. */
  readonly onCancel: (cascade: boolean) => void;
  /** `landed` is called once the daemon has done it. */
  readonly onReopen: (asked: ReopenAsked, landed: () => void) => void;
}

/**
 * Where a task stands: a command that landed has moved it once this changes. The counts tell of
 * the rows a list cut short leaves out.
 */
const placeOf = ({ card, holders, holderCount, pastCount }: ReadTask) =>
  JSON.stringify([card.state, holders.map(({ id }) => id), holderCount, pastCount]);

/**
 * One key for each thing asked, given again only while the last try of the same may have been
 * done: a try after no answer then can't do it twice.
 */
function useTryKey(newKey: () => string) {
  const unsettled = useRef<{ asked: string; key: string } | null>(null);
  return {
    keyFor: (what: object): string => {
      const asked = JSON.stringify(what);
      const key = unsettled.current?.asked === asked ? unsettled.current.key : newKey();
      unsettled.current = { asked, key };
      return key;
    },
    /** The try failed with `error`; a refusal settles it. */
    failed: (error: unknown) => {
      if (!mayBeDone(error)) unsettled.current = null;
    },
    landed: () => {
      unsettled.current = null;
    },
  };
}

interface Command {
  /** Where the task stood as it was first asked, as a try again may find it done already. */
  readonly from: string;
  readonly run: () => Promise<void>;
  readonly landed?: () => void;
  readonly failed: (error: unknown, again: () => void) => void;
}

/** Commands one task, once at a time. Opening again says in its form why it was refused; a cancel toasts. */
export function useTaskCommands(task: ReadTask): TaskCommands {
  const actions = useTaskActions();
  const { show, close } = useToast();
  const [sent, setSent] = useState<{ from: string; flying: boolean } | null>(null);
  const [refused, setRefused] = useState<string | null>(null);
  const flying = useRef(false);
  const said = useRef<string | null>(null);
  const tries = useTryKey(() => actions.newKey());
  const place = placeOf(task);
  const { id } = task.card;
  const called = task.card.shortId ?? task.card.title;
  const isPending = sent !== null && (sent.flying || sent.from === place);
  const pending = useRef(false);
  useEffect(() => {
    pending.current = isPending;
  }, [isPending]);

  const begin = useCallback(
    function start(command: Command) {
      if (flying.current || pending.current) return;
      flying.current = true;
      if (said.current !== null) close(said.current);
      said.current = null;
      setRefused(null);
      const { from, run, landed, failed } = command;
      setSent({ from, flying: true });
      run().then(
        () => {
          flying.current = false;
          setSent({ from, flying: false });
          landed?.();
        },
        (error: unknown) => {
          flying.current = false;
          setSent(null);
          failed(error, () => start(command));
        },
      );
    },
    [close],
  );

  return {
    isPending,
    refused,
    forgetRefusal: () => setRefused(null),
    onReopen: (asked, landed) => {
      const key = tries.keyFor({ asked, place });
      begin({
        from: place,
        run: () => actions.reopen(id, asked, key),
        landed: () => {
          tries.landed();
          landed();
        },
        failed: (error) => {
          tries.failed(error);
          setRefused(failureOf(error));
        },
      });
    },
    onCancel: (cascade) => {
      const key = actions.newKey();
      begin({
        from: place,
        run: () => actions.cancel(id, cascade, key),
        // Only one with no answer can be tried again, just as it was asked: a refusal is the
        // daemon's last word on it.
        failed: (error, again) => {
          said.current = show(`Couldn't cancel ${called}.`, {
            failure: true,
            detail: failureOf(error),
            ...(mayBeDone(error) ? { action: { label: "Try again", onAction: again } } : {}),
          });
        },
      });
    },
  };
}
