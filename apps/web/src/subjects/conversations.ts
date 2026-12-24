import { type HarnessId, type PastSession, PastSessionsResponse } from "@bazhen/protocol/web";
import { useEffect, useState } from "react";
import { useStores } from "../store/hooks.ts";

/** A folder's past conversation, for a new agent to go on from a copy of. */
export type Conversation = Pick<PastSession, "id" | "title" | "updatedAt">;

/**
 * The last conversation of a folder that no agent is on, null for none, whether it has others that
 * one is on, and when it was read; or why it can't be.
 */
export type LastConversation =
  | { readonly status: "reading" }
  | {
      readonly status: "ready";
      readonly last: Conversation | null;
      readonly hasHeld: boolean;
      readonly readAt: number;
    }
  | { readonly status: "failed"; readonly error: unknown };

/** How long a folder is left as it is before its conversations are asked for. */
const SETTLE_MS = 300;

/**
 * The last conversation `harness` had in `cwd` that no agent is on, as one that is on it may still
 * be adding to it. It is asked for once both have stood for `settleMs`, and never for no folder.
 */
export function useLastConversation(
  harness: HarnessId,
  cwd: string,
  settleMs = SETTLE_MS,
): LastConversation {
  const { client } = useStores();
  const [answer, setAnswer] = useState<{ asked: string; found: LastConversation } | null>(null);
  const asked = `/v1/harnesses/${harness}/sessions?cwd=${encodeURIComponent(cwd)}`;
  useEffect(() => {
    if (cwd === "") return undefined;
    const reading = new AbortController();
    const { signal } = reading;
    const land = (found: LastConversation) => {
      if (!signal.aborted) setAnswer({ asked, found });
    };
    const timer = setTimeout(() => {
      client.get(asked, PastSessionsResponse, { signal }).then(
        // The daemon gives the newest first.
        ({ sessions }) =>
          land({
            status: "ready",
            last: sessions.find(({ heldBy }) => heldBy === null) ?? null,
            hasHeld: sessions.some(({ heldBy }) => heldBy !== null),
            readAt: Date.now(),
          }),
        (error: unknown) => land({ status: "failed", error }),
      );
    }, settleMs);
    return () => {
      reading.abort();
      clearTimeout(timer);
    };
  }, [client, cwd, asked, settleMs]);
  return answer?.asked === asked ? answer.found : { status: "reading" };
}
