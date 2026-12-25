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
import { inTheme } from "./start-theme.ts";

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
  | "cols"
  | "rows"
> & {
  /** The key of the role to start it in, which gives its instructions; left out for none. */
  readonly role?: string;
};

/** A read of the `agent` view for its card. */
export const cardRead = {
  parse: (data: unknown) => AgentCard.parse(ViewResponse.parse(data).body.lists.agent?.[0]),
};

/**
 * The bytes of a project's name past which the `agent` view may have cut it, and not said so: it
 * cuts at 1024, before the character that would pass it.
 */
const WHOLE_NAME_BYTES = 960;

/** The most agents of a project read for its folders. */
const MOST_READ = 12;

/** What a project's live agents tell of it. */
export interface ProjectFacts {
  /**
   * Its whole name, which a list may cut; null for one so long that this may be cut too, as a
   * start in a cut name would make another project.
   */
  readonly name: string | null;
  /**
   * The folder every one of them is in that a person started, or every one where no person started
   * any; null when they differ, as where each has a worktree of its own, or when not all could be
   * read.
   */
  readonly folder: string | null;
  /**
   * The folders of those read, each once: those of agents a person started before the others, the
   * one last started in first.
   */
  readonly folders: readonly string[];
}

/** Starting an agent. It posts once under the key given, and rejects with a ProblemError. */
export interface LaunchActions {
  newKey(): string;
  /** Starts an agent, and gives its id. */
  launch(asked: AgentLaunch, key: string): Promise<string>;
  /** The name of the agent of `id`, as the daemon has it, asked for once: a toast waits on it. */
  nameOf(id: string): Promise<string>;
  /**
   * What the live agents of `ids`, all of one project, tell of it. It rejects when none can be
   * read, as when each has ended, or once `signal` aborts.
   */
  projectOf(ids: readonly string[], signal?: AbortSignal): Promise<ProjectFacts>;
}

export function useLaunchActions(): LaunchActions {
  const { client, startTheme } = useStores();
  return useMemo(() => {
    const card = (id: string, options: { signal?: AbortSignal | undefined; once?: boolean }) =>
      client.get(`/v1/views/agent?id=${encodeURIComponent(id)}`, cardRead, options);
    return {
      newKey: () => client.newKey(),
      launch: async ({ role, ...asked }, key) => {
        const path = role === undefined ? "/v1/agents" : `/v1/roles/${role}/agents`;
        const done = await client.act(
          path,
          { ...inTheme(startTheme), ...asked },
          key,
          LaunchAgentResponse,
        );
        return done.agentId;
      },
      nameOf: async (id) => (await card(id, { once: true })).name,
      projectOf: async (ids, signal) => {
        // An id begins with when its agent was made, so these are the newest.
        const newest = ids.toSorted((a, b) => b.localeCompare(a)).slice(0, MOST_READ);
        const reads = await Promise.allSettled(newest.map((id) => card(id, { signal })));
        signal?.throwIfAborted();
        const cards = reads.flatMap((read) => (read.status === "fulfilled" ? [read.value] : []));
        const [first] = cards;
        if (first === undefined) {
          throw reads.find((read) => read.status === "rejected")?.reason ?? new Error("no agent");
        }
        const bytes = new TextEncoder().encode(JSON.stringify(first.project)).length;
        const latest = cards.toSorted((a, b) =>
          (b.lastStartedAt ?? "").localeCompare(a.lastStartedAt ?? ""),
        );
        const byPeople = latest.filter(({ launchedBy }) => launchedBy === null);
        const byAgents = latest.filter(({ launchedBy }) => launchedBy !== null);
        const shared = new Set((byPeople.length === 0 ? byAgents : byPeople).map(({ cwd }) => cwd));
        const [folder = null] = shared;
        return {
          name: bytes > WHOLE_NAME_BYTES ? null : first.project,
          folder: cards.length === ids.length && shared.size === 1 ? folder : null,
          folders: [...new Set([...byPeople, ...byAgents].map(({ cwd }) => cwd))],
        };
      },
    };
  }, [client, startTheme]);
}

/**
 * Whether a launch, or a project's save, that failed with `error` may have been done all the same:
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
