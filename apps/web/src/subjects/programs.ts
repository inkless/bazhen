import {
  ProgramChangeRow,
  ProgramOffer,
  ProgramRow,
  ProgramsFields,
  TryProgramResponse,
  type ViewBody,
} from "@bazhen/protocol/web";
import { useCallback, useMemo } from "react";
import type { Async } from "../store/async.ts";
import { useStores, useView } from "../store/hooks.ts";
import { viewRef } from "../store/views.ts";
import { fieldsReader, rowReader } from "./rows.ts";

export type { ProgramChangeRow, ProgramOffer, ProgramRow, TryProgramResponse };

/** The programs config.toml names or a device confirmed, as the daemon serves them. */
export interface Programs {
  /** Why the whole table can't be used; null when it can. */
  readonly problem: string | null;
  /** Whether this browser may confirm, stop and try one, as only a paired one may. */
  readonly mayAct: boolean;
  /** Where the person's own rules for the approver go; null from a daemon that doesn't say. */
  readonly approverFile: string | null;
  readonly programs: readonly ProgramRow[];
  /** The latest confirmations and stops, the newest first. */
  readonly changes: readonly ProgramChangeRow[];
}

const VIEW = "programs";
const REF = viewRef(VIEW, {});

const rowOf = rowReader(VIEW, ProgramRow);
const changeOf = rowReader(VIEW, ProgramChangeRow);
const fieldsOf = fieldsReader(VIEW, ProgramsFields);

/** The person's programs, rendering again as one changes. */
export function usePrograms(): Async<Programs> {
  const stores = useStores();
  const [row, change, fields] = [rowOf(stores), changeOf(stores), fieldsOf(stores)];
  const select = useCallback(
    (body: ViewBody): Programs => ({
      problem: fields(body.fields)?.problem ?? null,
      mayAct: fields(body.fields)?.mayAct ?? false,
      approverFile: fields(body.fields)?.approverFile ?? null,
      programs: (body.lists.programs ?? []).flatMap((raw) => row(raw) ?? []),
      changes: (body.lists.changes ?? []).flatMap((raw) => change(raw) ?? []),
    }),
    [row, change, fields],
  );
  return useView(REF, select);
}

/** Whether a program waits for the person to read and confirm it. */
export const waits = ({ state, altered }: ProgramRow) =>
  state === "unconfirmed" || state === "changed" || (state === "confirmed" && altered);

/** What the person can do with a program, by its name. Each rejects with a ProblemError. */
export interface ProgramActions {
  /** What confirming it now would confirm, beside what is confirmed. */
  readonly offer: (name: string) => Promise<ProgramOffer>;
  /** Confirms what an offer of `digest` showed; a conflict when it changed since. */
  readonly confirm: (name: string, digest: string) => Promise<void>;
  readonly stop: (name: string) => Promise<void>;
  /** Runs what is confirmed once, and answers when it has ended. */
  readonly tryNow: (name: string) => Promise<TryProgramResponse>;
}

/** The daemon answers a confirmation or a stop with no body. */
const nothing = { parse: () => undefined };

export function useProgramActions(): ProgramActions {
  const { client } = useStores();
  return useMemo(() => {
    const path = (name: string, verb: string) => `/v1/programs/${encodeURIComponent(name)}/${verb}`;
    return {
      offer: (name) => client.get(path(name, "offer"), ProgramOffer),
      confirm: (name, digest) =>
        client.act(path(name, "confirm"), { digest }, client.newKey(), nothing),
      stop: (name) => client.act(path(name, "stop"), {}, client.newKey(), nothing),
      tryNow: (name) => client.act(path(name, "try"), {}, client.newKey(), TryProgramResponse),
    };
  }, [client]);
}
