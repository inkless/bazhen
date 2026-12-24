import type { Grant, TaskOutcome } from "@bazhen/protocol/web";
import { useCallback, useEffect, useRef, useState } from "react";
import { useToast } from "../../shell/toasts.tsx";
import { mayBeDone } from "../../subjects/launch.ts";
import { type ReopenAsked, useTaskActions } from "../../subjects/task.ts";
import { failureOf } from "../needs-you/NeedRowView.tsx";
import type { ReadTask } from "./TaskPage.tsx";

/** What a page's one command under way is, and the row it is on, if it is on one. */
export interface Pending {
  readonly verb: "assign" | "unassign" | "done" | "cancel" | "reopen";
  readonly on?: string;
}

/** What the person can do to a task from its page. */
export interface TaskCommands {
  /** Under way until the page shows what came of it; no other can start before then. */
  readonly pending: Pending | null;
  /** Why the last assignment or reopening was refused, until the next ask or `forgetRefusal`. */
  readonly refused: { readonly verb: Pending["verb"]; readonly why: string } | null;
  readonly forgetRefusal: () => void;
  /** `landed` is called once the daemon has done it. */
  readonly onAssign: (to: Grant, landed: () => void) => void;
  /** Takes the agent called `name` off, by its assignment. */
  readonly onUnassign: (assignmentId: string, name: string) => void;
  readonly onDone: () => void;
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
export function useTryKey(newKey: () => string) {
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

interface Command extends Pending {
  /** Where the task stood as it was first asked, as a try again may find it done already. */
  readonly from: string;
  readonly run: () => Promise<void>;
  readonly landed?: () => void;
  readonly failed: (error: unknown, again: () => void) => void;
}

/** Commands one task, once at a time. A refusal of what a form asked is the form's to say; others toast. */
export function useTaskCommands(task: ReadTask): TaskCommands {
  const actions = useTaskActions();
  const { show, close } = useToast();
  const [sent, setSent] = useState<(Pending & { from: string; flying: boolean }) | null>(null);
  const [refused, setRefused] = useState<TaskCommands["refused"]>(null);
  const flying = useRef(false);
  const said = useRef<string | null>(null);
  const tries = useTryKey(() => actions.newKey());
  const place = placeOf(task);
  const { id, title } = task.card;
  const pending = sent !== null && (sent.flying || sent.from === place) ? sent : null;
  const isPending = useRef(false);
  useEffect(() => {
    isPending.current = pending !== null;
  }, [pending]);

  const begin = useCallback(
    function start(command: Command) {
      if (flying.current || isPending.current) return;
      flying.current = true;
      if (said.current !== null) close(said.current);
      said.current = null;
      setRefused(null);
      const { run, landed, failed, ...what } = command;
      setSent({ ...what, flying: true });
      run().then(
        () => {
          flying.current = false;
          setSent({ ...what, flying: false });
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

  /**
   * Says in a toast that stays what didn't go through. Only one with no answer can be tried again,
   * just as it was asked: a refusal is the daemon's last word on it.
   */
  const toast = (message: string) => (error: unknown, again: () => void) => {
    said.current = show(message, {
      failure: true,
      detail: failureOf(error),
      ...(mayBeDone(error) ? { action: { label: "Try again", onAction: again } } : {}),
    });
  };
  /** Runs what a form asked, under one key for each thing asked of the task where it stands. */
  const fromForm = (
    verb: Pending["verb"],
    asked: object,
    run: (key: string) => Promise<void>,
    landed: () => void,
  ) => {
    const key = tries.keyFor({ asked, place });
    begin({
      verb,
      from: place,
      run: () => run(key),
      landed: () => {
        tries.landed();
        landed();
      },
      failed: (error) => {
        tries.failed(error);
        setRefused({ verb, why: failureOf(error) });
      },
    });
  };
  const finish = (outcome: TaskOutcome, cascade: boolean) => {
    const key = actions.newKey();
    return () => actions.finish(id, outcome, cascade, key);
  };

  return {
    pending,
    refused,
    forgetRefusal: () => setRefused(null),
    onAssign: (to, landed) => fromForm("assign", to, (key) => actions.assign(id, to, key), landed),
    onReopen: (asked, landed) =>
      fromForm("reopen", asked, (key) => actions.reopen(id, asked, key), landed),
    onUnassign: (assignmentId, name) => {
      const key = actions.newKey();
      begin({
        verb: "unassign",
        on: assignmentId,
        from: place,
        run: () => actions.unassign(id, assignmentId, key),
        failed: toast(`Couldn't take ${name} off ${title}.`),
      });
    },
    onDone: () =>
      begin({
        verb: "done",
        from: place,
        run: finish("done", false),
        failed: toast(`Couldn't mark ${title} done.`),
      }),
    onCancel: (cascade) =>
      begin({
        verb: "cancel",
        from: place,
        run: finish("cancelled", cascade),
        failed: toast(`Couldn't cancel ${title}.`),
      }),
  };
}
