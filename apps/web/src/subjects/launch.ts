import {
  AgentCard,
  DefaultAgentNameResponse,
  type LaunchAgentRequest,
  LaunchAgentResponse,
  type NameOrNone,
  ViewResponse,
} from "@bazhen/protocol/web";
import { useEffect, useMemo, useState } from "react";
import { useStores } from "../store/hooks.ts";
import { refusalOf } from "./refusal.ts";

/** What the person chose for a new agent; what is left out is the daemon's to choose. */
export type AgentLaunch = Pick<
  LaunchAgentRequest,
  | "harness"
  | "launcher"
  | "launcherDigest"
  | "cwd"
  | "name"
  | "project"
  | "instructions"
  | "permissionMode"
  | "session"
  | "model"
  | "effort"
  | "remote"
  | "cols"
  | "rows"
> & {
  /** The key of the preset to start it in, which gives its instructions; left out for none. */
  readonly preset?: string;
};

/** A read of the `agent` view for its card. */
export const cardRead = {
  parse: (data: unknown) => AgentCard.parse(ViewResponse.parse(data).body.lists.agent?.[0]),
};

/** An agent a launch started. */
export interface Launched {
  readonly id: string;
  /** Whether its effort is config.toml's and the harness couldn't say in time if its model takes it. */
  readonly effortUnchecked: boolean;
}

/** Starting an agent. It posts once under the key given, and rejects with a ProblemError. */
export interface LaunchActions {
  newKey(): string;
  launch(asked: AgentLaunch, key: string): Promise<Launched>;
  /** The name of the agent of `id`, as the daemon has it, asked for once: a toast waits on it. */
  nameOf(id: string): Promise<string>;
}

export function useLaunchActions(): LaunchActions {
  const { client } = useStores();
  return useMemo(() => {
    return {
      newKey: () => client.newKey(),
      launch: async ({ preset, ...asked }, key) => {
        const path = preset === undefined ? "/v1/agents" : `/v1/presets/${preset}/agents`;
        const done = await client.act(path, asked, key, LaunchAgentResponse);
        return { id: done.agentId, effortUnchecked: done.effortUnchecked === true };
      },
      nameOf: async (id) => {
        const path = `/v1/views/agent?id=${encodeURIComponent(id)}`;
        return (await client.get(path, cardRead, { once: true })).name;
      },
    };
  }, [client]);
}

/**
 * Whether a launch, or a project's making, that failed with `error` may have been done all the same:
 * no answer came, or the daemon couldn't tell. Asked again under the same key, it isn't done twice.
 */
export function mayBeDone(error: unknown): boolean {
  const { code } = refusalOf(error);
  return code === null || code === undefined || code === "unavailable";
}

/** How long a folder is left as it is before its default name is asked for. */
const SETTLE_MS = 300;

/** What the daemon says of a start before it is asked for. */
export interface StartPreview {
  /** What an agent given no name would be called; null until that is known. */
  readonly name: string | null;
  /** Why no agent can start in the folder, as the daemon refused it; null if none is known. */
  readonly refusal: unknown;
}

const NO_PREVIEW: StartPreview = { name: null, refusal: null };

/** The preview of a start in `cwd` and `project`, once both have stood for `settleMs`. */
export function useStartPreview(
  cwd: string,
  project: NameOrNone | undefined,
  settleMs = SETTLE_MS,
): StartPreview {
  const { client } = useStores();
  const [answer, setAnswer] = useState<{
    cwd: string;
    asked: string;
    preview: StartPreview;
  } | null>(null);
  const asked = JSON.stringify([cwd, project]);
  useEffect(() => {
    if (cwd === "") return undefined;
    let current = true;
    const timer = setTimeout(() => {
      client
        .act(
          "/v1/agents/default-name",
          { cwd, ...(project === undefined ? {} : { project }) },
          client.newKey(),
          DefaultAgentNameResponse,
        )
        .then(
          ({ name }) => {
            if (current) setAnswer({ cwd, asked, preview: { name, refusal: null } });
          },
          (error: unknown) => {
            // Any other failure says nothing of the folder, and Start says it if it lasts.
            if (!current || refusalOf(error).code !== "invalid_request") return;
            setAnswer({ cwd, asked, preview: { name: null, refusal: error } });
          },
        );
    }, settleMs);
    return () => {
      current = false;
      clearTimeout(timer);
    };
  }, [client, cwd, project, asked, settleMs]);
  if (answer?.asked === asked) return answer.preview;
  // A folder refused stays so in another project, though the name is asked for again.
  return answer?.cwd === cwd ? { name: null, refusal: answer.preview.refusal } : NO_PREVIEW;
}
