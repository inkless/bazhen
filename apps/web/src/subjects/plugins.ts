import {
  PluginChangeRow,
  type PluginContents,
  type PluginFile,
  PluginOffer,
  PluginRow,
  PluginsFields,
  type ViewBody,
} from "@bazhen/protocol/web";
import { useCallback, useMemo } from "react";
import type { Async } from "../store/async.ts";
import { useStores, useView } from "../store/hooks.ts";
import { viewRef } from "../store/views.ts";
import { fieldsReader, rowReader } from "./rows.ts";

export type { PluginChangeRow, PluginContents, PluginFile, PluginOffer, PluginRow };

/** The plugins in their folder, in config.toml or once confirmed, as the daemon serves them. */
export interface Plugins {
  /** What is wrong with the folder of plugins, or with `[plugins]` itself. */
  readonly problems: readonly string[];
  /** How many more wait to be confirmed than are listed. */
  readonly more: number;
  readonly plugins: readonly PluginRow[];
  /** The latest confirmations and stops, the newest first. */
  readonly changes: readonly PluginChangeRow[];
}

const VIEW = "plugins";
const REF = viewRef(VIEW, {});

const rowOf = rowReader(VIEW, PluginRow);
const changeOf = rowReader(VIEW, PluginChangeRow);
const fieldsOf = fieldsReader(VIEW, PluginsFields);

/** The person's plugins, rendering again as one changes. */
export function usePlugins(): Async<Plugins> {
  const stores = useStores();
  const [row, change, fields] = [rowOf(stores), changeOf(stores), fieldsOf(stores)];
  const select = useCallback(
    (body: ViewBody): Plugins => {
      const read = fields(body.fields);
      return {
        problems: read?.problems ?? [],
        more: read?.more ?? 0,
        plugins: (body.lists.plugins ?? []).flatMap((raw) => row(raw) ?? []),
        changes: (body.lists.changes ?? []).flatMap((raw) => change(raw) ?? []),
      };
    },
    [row, change, fields],
  );
  return useView(REF, select);
}

/**
 * Whether a plugin waits for the person to read and confirm it. One whose folder is as it was
 * confirmed, and that doesn't run, was changed in the daemon's database.
 */
export const pluginWaits = ({ state, wontRun }: PluginRow) =>
  state === "waiting" || state === "changed" || (state === "confirmed" && wontRun !== null);

/** What the person can do with a plugin, by its name. Each rejects with a ProblemError. */
export interface PluginActions {
  /** What confirming it now would confirm, beside what is confirmed. */
  readonly offer: (name: string) => Promise<PluginOffer>;
  /** Confirms what an offer of `fingerprint` showed; a conflict when it changed since. */
  readonly confirm: (name: string, fingerprint: string) => Promise<void>;
  readonly stop: (name: string) => Promise<void>;
}

/** The daemon answers a confirmation or a stop with no body. */
const nothing = { parse: () => undefined };

export function usePluginActions(): PluginActions {
  const { client } = useStores();
  return useMemo(() => {
    const path = (name: string, verb: string) => `/v1/plugins/${encodeURIComponent(name)}/${verb}`;
    return {
      offer: (name) => client.get(path(name, "offer"), PluginOffer),
      confirm: (name, fingerprint) =>
        client.act(path(name, "confirm"), { fingerprint }, client.newKey(), nothing),
      stop: (name) => client.act(path(name, "stop"), {}, client.newKey(), nothing),
    };
  }, [client]);
}
