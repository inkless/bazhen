import {
  AgentCard,
  AgentCommandResponse,
  AgentLive,
  AgentPageFields,
  type BusyShell,
  ObservedRow,
  ShellRow,
  type ViewBody,
} from "@bazhen/protocol/web";
import { useCallback, useMemo } from "react";
import type { Async } from "../store/async.ts";
import { useKeptView, useStores, useView } from "../store/hooks.ts";
import { viewRef } from "../store/views.ts";
import { fieldsReader, rowReader } from "./rows.ts";
import { inTheme } from "./start-theme.ts";

export type { AgentCard, AgentLive, ObservedRow, ShellRow };

/** One agent, its shells and its messages. A count is null when this build can't read it. */
export interface AgentDetail {
  /** Null when this build can't read it. */
  readonly card: AgentCard | null;
  /** What changes as it works, apart so that a change of it leaves the card the same object. */
  readonly live: AgentLive | null;
  /** Its open shells, the oldest, of `shellCount`. */
  readonly shells: readonly ShellRow[];
  readonly shellCount: number | null;
  /** How many of its items wait on the person. */
  readonly attentionCount: number | null;
  /** The messages it sent or was sent, the newest first, of `messageCount`. */
  readonly messages: readonly ObservedRow[];
  readonly messageCount: number | null;
}

const VIEW = "agent";
const cardReader = rowReader(VIEW, AgentCard);
const liveReader = rowReader(VIEW, AgentLive);
const shellReader = rowReader(VIEW, ShellRow);
const messageReader = rowReader(VIEW, ObservedRow);
const countReader = fieldsReader(VIEW, AgentPageFields);

/**
 * One agent, rendering again on each change; its rows keep their identity. Kept for a while after,
 * so that going back to an agent, or the window becoming compact, draws it at once.
 */
export function useAgent(id: string): Async<AgentDetail> {
  const stores = useStores();
  const select = useCallback(
    (body: ViewBody): AgentDetail => {
      const { agent = [], live = [], shells = [], observed = [] } = body.lists;
      const counts = countReader(stores)(body.fields);
      return {
        card: agent.map(cardReader(stores))[0] ?? null,
        live: live.map(liveReader(stores))[0] ?? null,
        shells: shells.flatMap((raw) => shellReader(stores)(raw) ?? []),
        shellCount: counts?.shellCount ?? null,
        attentionCount: counts?.attentionCount ?? null,
        messages: observed.flatMap((raw) => messageReader(stores)(raw) ?? []),
        messageCount: counts?.observedCount ?? null,
      };
    },
    [stores],
  );
  const ref = useMemo(() => viewRef(VIEW, { id }), [id]);
  useKeptView(ref);
  return useView(ref, select);
}

/** An agent as the person saw it: one started again since refuses what is asked of it. */
export type SeenAgent = { readonly id: string; readonly generation: number };

/** The digest of an agent's launcher as the person saw it; null for none, or one not read. */
export type SeenLauncher = string | null;

/** Which shells outlive a close, and the programs the person was shown it would end. */
export type ClosedShells = { keepShells: string[]; confirmedBusy: BusyShell[] };

/**
 * What the person can do to an agent. Each posts once under the key given, which a try again gives
 * again so it can't happen twice, and rejects with a ProblemError; the view says what came of it.
 */
export interface AgentActions {
  newKey(): string;
  rename(id: string, name: string, key: string): Promise<void>;
  /** Stands it before the rest of its project, or puts it back among them. */
  pin(id: string, pinned: boolean, key: string): Promise<void>;
  /** Starts it again in the terminal it has, through its launcher only if that is as `seen`. */
  respawn(agent: SeenAgent, seen: SeenLauncher, key: string): Promise<void>;
  /**
   * Stops a running one and starts it again on its conversation, through its launcher only if that
   * is as `seen`. One at work is refused unless `confirmed`.
   */
  restart(agent: SeenAgent, seen: SeenLauncher, confirmed: boolean, key: string): Promise<void>;
  /**
   * Starts a lost one in a new terminal, on its last session unless `fresh`, through its launcher
   * only if that is as `seen`.
   */
  relaunch(agent: SeenAgent, seen: SeenLauncher, fresh: boolean, key: string): Promise<void>;
  close(agent: SeenAgent, shells: ClosedShells, key: string): Promise<void>;
  /** Records one that is closing as closed, though its process may still run. */
  forceClose(agent: SeenAgent, key: string): Promise<void>;
}

const asSeen = (seen: SeenLauncher) => (seen === null ? {} : { launcherDigest: seen });

export function useAgentActions(): AgentActions {
  const { client, startTheme } = useStores();
  return useMemo(() => {
    const post = async (id: string, verb: string, body: object, key: string) => {
      const path = `/v1/agents/${encodeURIComponent(id)}/${verb}`;
      await client.act(path, body, key, AgentCommandResponse);
    };
    return {
      newKey: () => client.newKey(),
      rename: (id, name, key) => post(id, "rename", { name }, key),
      pin: (id, pinned, key) => post(id, "pin", { pinned }, key),
      respawn: ({ id, generation }, seen, key) =>
        post(id, "respawn", { generation, ...asSeen(seen), ...inTheme(startTheme) }, key),
      restart: ({ id, generation }, seen, confirmed, key) => {
        const busy = confirmed ? { confirmBusy: true } : {};
        const body = { generation, ...busy, ...asSeen(seen), ...inTheme(startTheme) };
        return post(id, "restart", body, key);
      },
      relaunch: ({ id, generation }, seen, fresh, key) =>
        post(id, "relaunch", { generation, fresh, ...asSeen(seen), ...inTheme(startTheme) }, key),
      close: ({ id, generation }, shells, key) => post(id, "close", { generation, ...shells }, key),
      forceClose: ({ id, generation }, key) => post(id, "close", { generation, force: true }, key),
    };
  }, [client, startTheme]);
}
