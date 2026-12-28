import {
  ComputerRow,
  ComputersFields,
  type ConnectComputerRequest,
  TurnedAwayRow,
  type ViewBody,
} from "@bazhen/protocol/web";
import { useCallback, useMemo } from "react";
import type { Async } from "../store/async.ts";
import { useStores, useView } from "../store/hooks.ts";
import { viewRef } from "../store/views.ts";
import { fieldsReader, rowReader } from "./rows.ts";

export type { ComputerRow, TurnedAwayRow };

/** The other computers whose agents exchange messages with those here, as the daemon serves them. */
export interface Computers {
  /** Why the whole table in config.toml can't be used; null when it can. */
  readonly problem: string | null;
  /** Whether this device may connect, disconnect and forget one. */
  readonly mayAct: boolean;
  /** What another computer calls this one, or null. */
  readonly calledThere: string | null;
  readonly computers: readonly ComputerRow[];
  /** Those that connected by themselves and weren't let in, the newest first. */
  readonly turnedAway: readonly TurnedAwayRow[];
}

const VIEW = "computers";
const REF = viewRef(VIEW, {});

const rowOf = rowReader(VIEW, ComputerRow);
const turnedAwayOf = rowReader(VIEW, TurnedAwayRow);
const fieldsOf = fieldsReader(VIEW, ComputersFields);

/**
 * The other computers, rendering again as one changes. While this is drawn the daemon tries those it
 * can't reach more often, so only what shows them may use it.
 */
export function useComputers(): Async<Computers> {
  const stores = useStores();
  const [row, turnedAway, fields] = [rowOf(stores), turnedAwayOf(stores), fieldsOf(stores)];
  const select = useCallback(
    (body: ViewBody): Computers => {
      const read = fields(body.fields);
      return {
        problem: read?.problem ?? null,
        mayAct: read?.mayAct ?? false,
        calledThere: read?.calledThere ?? null,
        computers: (body.lists.computers ?? []).flatMap((raw) => row(raw) ?? []),
        turnedAway: (body.lists.turnedAway ?? []).flatMap((raw) => turnedAway(raw) ?? []),
      };
    },
    [row, turnedAway, fields],
  );
  return useView(REF, select);
}

/** What the person can do about another computer. Each rejects with a ProblemError. */
export interface ComputerActions {
  /**
   * Connects the one config.toml names `name`, by `ssh` as the person read it; a conflict when that
   * changed since. `accepts` is the id of another Bazhen that answers there, taken in its place.
   */
  readonly connect: (name: string, ssh: string, accepts?: string) => Promise<void>;
  /** Ends the connection, and gives up the messages that wait. */
  readonly disconnect: (name: string) => Promise<void>;
  readonly retry: (name: string) => Promise<void>;
  /** Forgets one that connected by itself, by its id. */
  readonly forget: (id: string) => Promise<void>;
}

/** The daemon answers each with no body. */
const nothing = { parse: () => undefined };

export function useComputerActions(): ComputerActions {
  const { client } = useStores();
  return useMemo(() => {
    const act = (of: string, verb: string, body: object = {}) =>
      client.act(`/v1/computers/${encodeURIComponent(of)}/${verb}`, body, client.newKey(), nothing);
    return {
      connect: (name, ssh, accepts) => {
        const asked: ConnectComputerRequest = accepts === undefined ? { ssh } : { ssh, accepts };
        return act(name, "connect", asked);
      },
      disconnect: (name) => act(name, "disconnect"),
      retry: (name) => act(name, "retry"),
      forget: (id) => act(id, "forget"),
    };
  }, [client]);
}
