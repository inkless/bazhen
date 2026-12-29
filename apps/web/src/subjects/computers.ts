import {
  type ChangeComputerRequest,
  ComputerRow,
  ComputersFields,
  type ConnectComputerRequest,
  type NameComputerRequest,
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
  /** What the person calls this computer, or null. */
  readonly name: string | null;
  /** This computer's host name; null until it is known. */
  readonly host: string | null;
  /** Whether this device may turn messages with one on and off. */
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
        name: read?.name ?? null,
        host: read?.host ?? null,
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

/** What the person can do about this computer, and by its id about another. Each rejects with a ProblemError. */
export interface ComputerActions {
  /** Calls this computer `name` from now on, or by its host's name for null. */
  readonly name: (name: string | null) => Promise<void>;
  /** Turns messages with it on, over the `ssh` and by the name the person sees. */
  readonly connect: (id: string, by: ConnectComputerRequest) => Promise<void>;
  /** Has those that are on go by another `ssh` or name from now on; it turns none on. */
  readonly change: (id: string, to: ChangeComputerRequest) => Promise<void>;
  /** Turns them off, and gives up those that wait. */
  readonly disconnect: (id: string) => Promise<void>;
  readonly retry: (id: string) => Promise<void>;
}

/** The daemon answers each with no body. */
const nothing = { parse: () => undefined };

export function useComputerActions(): ComputerActions {
  const { client } = useStores();
  return useMemo(() => {
    const act = (id: string, verb: string, body: object = {}) =>
      client.act(`/v1/computers/${encodeURIComponent(id)}/${verb}`, body, client.newKey(), nothing);
    return {
      name: async (name) => {
        const body: NameComputerRequest = { name };
        await client.act("/v1/computer/name", body, client.newKey(), nothing);
        // The page's title goes by what health says.
        client.askHealth();
      },
      connect: (id, by) => act(id, "connect", by),
      change: (id, to) => act(id, "change", to),
      disconnect: (id) => act(id, "disconnect"),
      retry: (id) => act(id, "retry"),
    };
  }, [client]);
}
