import { useState } from "react";
import { refusalOf } from "../../subjects/refusal.ts";
import { messageOf } from "./program-words.ts";

/** What came of the last Stop, with when what it was to stop was confirmed. */
type Stopping = "pending" | { readonly why: string; readonly of: string | undefined };

/**
 * Stops by `stop`, once a press, what was confirmed at `confirmedAt`, then calls `onStopped`; and
 * why the last one didn't work, until another confirmation, or none, is in its place.
 */
export function useStop(
  stop: () => Promise<void>,
  confirmedAt: string | undefined,
  onStopped: () => void,
) {
  const [stopping, setStopping] = useState<Stopping | null>(null);
  // Once the row shows another confirmation, or none, what came of a Stop is of the past.
  const refused = stopping !== "pending" && stopping?.of === confirmedAt ? stopping : null;
  const start = () => {
    setStopping("pending");
    stop().then(
      () => {
        setStopping(null);
        onStopped();
      },
      (error: unknown) => setStopping({ why: notStopped(error), of: confirmedAt }),
    );
  };
  return { isPending: stopping === "pending", refused, start };
}

/** Why a Stop didn't work, or that nobody knows: a lost answer has no code of the daemon's. */
function notStopped(error: unknown): string {
  const isRefused = typeof refusalOf(error).code === "string";
  return `${isRefused ? "It wasn't stopped" : "It isn't known whether it stopped"}: ${messageOf(error)}`;
}
