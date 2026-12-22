import {
  AgentCard,
  DefaultAgentNameResponse,
  type LaunchAgentRequest,
  LaunchAgentResponse,
  ViewResponse,
} from "@bazhen/protocol/web";
import { useEffect, useMemo, useState } from "react";
import { useStores } from "../store/hooks.ts";
import { refusalOf } from "./refusal.ts";

/** What the person chose for a new agent; what is left out is the daemon's to choose. */
export type AgentLaunch = Pick<LaunchAgentRequest, "harness" | "cwd" | "name">;

/** A read of the `agent` view for its name, as a launch answers only with ids. */
const nameRead = {
  parse: (data: unknown) => AgentCard.parse(ViewResponse.parse(data).body.lists.agent?.[0]).name,
};

/** Starting an agent. It posts once under the key given, and rejects with a ProblemError. */
export interface LaunchActions {
  newKey(): string;
  /** Starts an agent, and gives its id. */
  launch(asked: AgentLaunch, key: string): Promise<string>;
  /** The name of the agent of `id`, as the daemon has it. */
  nameOf(id: string): Promise<string>;
}

export function useLaunchActions(): LaunchActions {
  const { client } = useStores();
  return useMemo(
    () => ({
      newKey: () => client.newKey(),
      launch: async (asked, key) => {
        const done = await client.act("/v1/agents", asked, key, LaunchAgentResponse);
        return done.agentId;
      },
      nameOf: (id) => client.get(`/v1/views/agent?id=${encodeURIComponent(id)}`, nameRead),
    }),
    [client],
  );
}

/**
 * Whether a launch that failed with `error` may have started its agent all the same: no answer
 * came, or the daemon couldn't tell. Asked again under the same key, it can't start a second.
 */
export function mayHaveStarted(error: unknown): boolean {
  const { code } = refusalOf(error);
  return code === null || code === undefined || code === "unavailable";
}

/** How long a folder is left as it is before its default name is asked for. */
const SETTLE_MS = 300;

/**
 * What an agent started in `cwd` with no name would be called, once `cwd` has stood for `settleMs`;
 * null until then, and for a folder the daemon gives no name for.
 */
export function useDefaultName(cwd: string, settleMs = SETTLE_MS): string | null {
  const { client } = useStores();
  const [answer, setAnswer] = useState<{ cwd: string; name: string } | null>(null);
  useEffect(() => {
    if (cwd === "") return undefined;
    let current = true;
    const timer = setTimeout(() => {
      client
        .act("/v1/agents/default-name", { cwd }, client.newKey(), DefaultAgentNameResponse)
        .then(
          ({ name }) => {
            if (current) setAnswer({ cwd, name });
          },
          // Start says what is wrong with the folder; a hint that can't be given is left out.
          () => undefined,
        );
    }, settleMs);
    return () => {
      current = false;
      clearTimeout(timer);
    };
  }, [client, cwd, settleMs]);
  return answer?.cwd === cwd ? answer.name : null;
}
