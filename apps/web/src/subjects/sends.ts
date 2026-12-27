import { type Activity, AgentLive, SendMessageResponse, type ViewBody } from "@bazhen/protocol/web";
import { useCallback, useMemo, useSyncExternalStore } from "react";
import { useStores } from "../store/hooks.ts";
import type { Send, Sends } from "../store/sends.ts";
import { type ViewStores, topics } from "../store/views.ts";
import { agentRef } from "./agent.ts";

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
  /** Watches from now on for a turn of the agent's to begin. */
  readonly watchTurn: (timers: Timers) => TurnWatch;
}

export interface TurnWatch {
  /** Whether one did, by `ms` from now, or was under way already. */
  readonly began: (ms: number) => Promise<boolean>;
  readonly stop: () => void;
}

interface Timers {
  readonly setTimeout: (run: () => void, ms: number) => unknown;
}

/** What an agent does while it waits for the person, and so is no sign of a turn it began. */
const ASKS: ReadonlySet<Activity["value"]> = new Set(["waiting_input", "needs_approval"]);

function activityIn(body: ViewBody | undefined): Activity | null {
  const live = AgentLive.safeParse(body?.lists["live"]?.[0]);
  return live.success ? live.data.activity : null;
}

function watchTurn(views: ViewStores, agentId: string, timers: Timers): TurnWatch {
  const ref = agentRef(agentId);
  const now = () => {
    const read = views.body(ref);
    return activityIn(read.status === "loading" ? undefined : read.data);
  };
  const before = now();
  let hasBegun = false;
  let tell: (() => void) | null = null;
  const look = () => {
    const is = now();
    const isNew = is !== null && is.observedAt !== before?.observedAt && !ASKS.has(is.value);
    if (is?.value !== "working" && !isNew) return;
    hasBegun = true;
    tell?.();
  };
  const stop = views.watch(ref, topics.body, look);
  look();
  return {
    async began(ms) {
      if (!hasBegun) {
        await new Promise<void>((resolve) => {
          tell = resolve;
          timers.setTimeout(resolve, ms);
        });
      }
      return hasBegun;
    },
    stop,
  };
}

/** The last send of comments to the agent of `agentId`, and what can be done to it. */
export function useSend(agentId: string): {
  readonly send: Send | null;
  readonly act: SendActions;
} {
  const { client, sends, views } = useStores();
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
      watchTurn: (timers) => watchTurn(views, agentId, timers),
    }),
    [client, sends, views, agentId, last],
  );
  return { send, act };
}
