import { SendMessageResponse } from "@bazhen/protocol/web";
import { useCallback, useMemo, useSyncExternalStore } from "react";
import { useStores } from "../store/hooks.ts";
import type { Send, Sends } from "../store/sends.ts";

export type { Send };

/** What the page does to an agent's sends. */
export interface SendActions {
  /** What came of the last one, read now. */
  readonly last: () => Send | null;
  readonly begin: () => boolean;
  readonly end: (came: Parameters<Sends["end"]>[1]) => void;
  readonly clear: () => void;
  /** Hands `body` to the agent's mailbox; the same words under the same `key` arrive once. */
  readonly post: (body: string, key: string) => Promise<unknown>;
  readonly newKey: () => string;
}

/** The last send of comments to the agent of `agentId`, and what can be done to it. */
export function useSend(agentId: string): {
  readonly send: Send | null;
  readonly act: SendActions;
} {
  const { client, sends } = useStores();
  const last = useCallback(() => sends.of(agentId), [sends, agentId]);
  const send = useSyncExternalStore(sends.watch, last);
  const act = useMemo(
    (): SendActions => ({
      last,
      begin: () => sends.begin(agentId),
      end: (came) => sends.end(agentId, came),
      clear: () => sends.clear(agentId),
      post: (body, key) =>
        client.act(
          `/v1/agents/${encodeURIComponent(agentId)}/messages`,
          { body },
          key,
          SendMessageResponse,
        ),
      newKey: () => client.newKey(),
    }),
    [client, sends, agentId, last],
  );
  return { send, act };
}
