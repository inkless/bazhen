import { type ReactNode, useCallback, useEffect, useRef, useState } from "react";
import { failedFor, useToast } from "../../shell/toasts.tsx";
import type { NeedActions, NeedRow } from "../../subjects/needs-you.ts";
import { FAILED, failureOf, saidNo } from "../../subjects/refusal.ts";
import { whose } from "./card-kinds.tsx";

/**
 * One try of an action on a row, kept under its key so trying again can't do it twice. It is
 * pending while its request is in flight, whatever the row does meanwhile, and once it lands,
 * until the row it was made on changes, as the view says the daemon did it. A refusal stays
 * until it's tried again.
 */
interface Attempt {
  readonly label: string;
  /** For words sent: what to say of a failure that isn't the daemon's no, as they may be there. */
  readonly doubt: ReactNode;
  readonly key: string;
  readonly run: (key: string) => Promise<void>;
  readonly row: NeedRow;
  readonly flying: boolean;
  readonly failure: string | null;
  /** The failure was the daemon's no. */
  readonly refused: boolean;
}

export function useAttempt(row: NeedRow, actions: NeedActions) {
  const [attempt, setAttempt] = useState<Attempt | null>(null);
  const current =
    attempt !== null && (attempt.flying || attempt.failure !== null || attempt.row === row)
      ? attempt
      : null;
  const pending = current !== null && current.failure === null;
  const start = useCallback((next: Attempt) => {
    setAttempt(next);
    const settle = (failure: string | null, refused = false) =>
      setAttempt((was) => (was === next ? { ...next, flying: false, failure, refused } : was));
    next.run(next.key).then(
      () => settle(null),
      (error: unknown) => settle(failureOf(error), saidNo(error)),
    );
  }, []);
  const act = (label: string, run: (key: string) => Promise<void>, doubt?: ReactNode) => {
    if (pending) return;
    const key = actions.newKey();
    start({ label, doubt, key, run, row, flying: true, failure: null, refused: false });
  };
  useRefusalToast(current, row, start);
  return { act, pending, flying: current?.flying === true, label: current?.label };
}

/**
 * Says a refused attempt in a toast that stays, naming whom its row is about, with a try again
 * under the same key, made on the row as it is then. It closes once the attempt is tried again or
 * replaced, or the row goes.
 */
function useRefusalToast(current: Attempt | null, row: NeedRow, start: (next: Attempt) => void) {
  const { show, close } = useToast();
  const latest = useRef(row);
  useEffect(() => {
    latest.current = row;
  }, [row]);
  const refused = current !== null && current.failure !== null ? current : null;
  useEffect(() => {
    if (refused === null) return undefined;
    const words = refused.failure;
    const said = refused.refused ? undefined : refused.doubt;
    const detail = [
      words === null || words === FAILED ? [] : words,
      refused.doubt === undefined
        ? []
        : "Try again sends the words you sent, not any written since.",
    ].flat();
    const key = show(said ?? failedFor(refused.label, whose(refused.row)), {
      failure: true,
      detail: detail.length === 0 ? undefined : detail.join(" "),
      action: {
        label: "Try again",
        onAction: () => start({ ...refused, row: latest.current, flying: true, failure: null }),
      },
    });
    return () => close(key);
  }, [refused, show, close, start]);
}
