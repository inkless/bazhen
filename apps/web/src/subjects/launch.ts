import {
  AgentCard,
  DefaultAgentNameResponse,
  type LaunchAgentRequest,
  LaunchAgentResponse,
  type NameOrNone,
  type RoleDefinition,
  RolesResponse,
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
const cardRead = {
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
   * The folder every one of them is in; null when they differ, as where each has a worktree of its
   * own, or when not all could be read.
   */
  readonly folder: string | null;
  /** The folders of those read, each once, the one an agent last started in first. */
  readonly folders: readonly string[];
}

/** Starting an agent. It posts once under the key given, and rejects with a ProblemError. */
export interface LaunchActions {
  newKey(): string;
  /** Starts an agent, and gives its id. */
  launch(asked: AgentLaunch, key: string): Promise<string>;
  /** The name of the agent of `id`, as the daemon has it. */
  nameOf(id: string): Promise<string>;
  /**
   * What the live agents of `ids`, all of one project, tell of it. It rejects when none can be
   * read, as when each has ended.
   */
  projectOf(ids: readonly string[]): Promise<ProjectFacts>;
}

export function useLaunchActions(): LaunchActions {
  const { client, startTheme } = useStores();
  return useMemo(() => {
    const card = (id: string) =>
      client.get(`/v1/views/agent?id=${encodeURIComponent(id)}`, cardRead);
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
      nameOf: async (id) => (await card(id)).name,
      projectOf: async (ids) => {
        // An id begins with when its agent was made, so these are the newest.
        const newest = ids.toSorted((a, b) => b.localeCompare(a)).slice(0, MOST_READ);
        const reads = await Promise.allSettled(newest.map(card));
        const cards = reads.flatMap((read) => (read.status === "fulfilled" ? [read.value] : []));
        const [first] = cards;
        if (first === undefined) {
          throw reads.find((read) => read.status === "rejected")?.reason ?? new Error("no agent");
        }
        const bytes = new TextEncoder().encode(JSON.stringify(first.project)).length;
        const isOneFolder =
          cards.length === ids.length && cards.every(({ cwd }) => cwd === first.cwd);
        return {
          name: bytes > WHOLE_NAME_BYTES ? null : first.project,
          folder: isOneFolder ? first.cwd : null,
          folders: [
            ...new Set(
              cards
                .toSorted((a, b) => (b.lastStartedAt ?? "").localeCompare(a.lastStartedAt ?? ""))
                .map(({ cwd }) => cwd),
            ),
          ],
        };
      },
    };
  }, [client, startTheme]);
}

/**
 * Whether a launch that failed with `error` may have started its agent all the same: no answer
 * came, or the daemon couldn't tell. Asked again under the same key, it can't start a second.
 */
export function mayHaveStarted(error: unknown): boolean {
  const { code } = refusalOf(error);
  return code === null || code === undefined || code === "unavailable";
}

/** The roles an agent may be started in, or why they can't be read. */
export type Roles =
  | { readonly status: "loading" }
  | { readonly status: "ready"; readonly roles: readonly RoleDefinition[] }
  | { readonly status: "failed"; readonly error: unknown };

/** The roles the daemon has, asked for once `isWanted`. */
export function useRoles(isWanted: boolean): Roles {
  const { client } = useStores();
  const [read, setRead] = useState<Roles>({ status: "loading" });
  useEffect(() => {
    if (!isWanted) return undefined;
    let current = true;
    client.get("/v1/roles", RolesResponse).then(
      ({ roles }) => {
        if (current) setRead({ status: "ready", roles });
      },
      (error: unknown) => {
        if (current) setRead({ status: "failed", error });
      },
    );
    return () => {
      current = false;
    };
  }, [client, isWanted]);
  return read;
}

/** How long a folder is left as it is before its default name is asked for. */
const SETTLE_MS = 300;

/**
 * What an agent started in `cwd` and `project`, with no name would be called, once
 * both have stood for `settleMs`; null until then, and for a folder the daemon gives no name for.
 */
export function useDefaultName(
  cwd: string,
  project: NameOrNone | undefined,
  settleMs = SETTLE_MS,
): string | null {
  const { client } = useStores();
  const [answer, setAnswer] = useState<{ asked: string; name: string } | null>(null);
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
            if (current) setAnswer({ asked, name });
          },
          // Start says what is wrong with the folder; a hint that can't be given is left out.
          () => undefined,
        );
    }, settleMs);
    return () => {
      current = false;
      clearTimeout(timer);
    };
  }, [client, cwd, project, asked, settleMs]);
  return answer?.asked === asked ? answer.name : null;
}
