import {
  ConfigFields,
  ConfigMistake,
  ConfigWaiting,
  ReloadConfigResponse,
  type ViewBody,
} from "@bazhen/protocol/web";
import { useCallback, useMemo } from "react";
import type { Async } from "../store/async.ts";
import { useStores, useView } from "../store/hooks.ts";
import { viewRef } from "../store/views.ts";
import { fieldsReader, rowReader } from "./rows.ts";

export type { ConfigMistake, ConfigWaiting };

/** What of config.toml, as the daemon last read it, doesn't count. */
export interface ConfigFile {
  /** Whether this browser may have the daemon read it again, as only a paired one may. */
  readonly mayReload: boolean;
  /** Whether there is a file that couldn't be read, of which nothing more is known. */
  readonly unread: boolean;
  /** Where the first mistakes are, of `mistakeCount`; any one kept the whole file from counting. */
  readonly mistakes: readonly ConfigMistake[];
  readonly mistakeCount: number;
  /** The first settings that wait for a restart, of `waitingCount`. */
  readonly waiting: readonly ConfigWaiting[];
  readonly waitingCount: number;
}

const VIEW = "config";
const REF = viewRef(VIEW, {});

const mistakeOf = rowReader(VIEW, ConfigMistake);
const waitingOf = rowReader(VIEW, ConfigWaiting);
const fieldsOf = fieldsReader(VIEW, ConfigFields);

/** What of config.toml doesn't count, rendering again once the daemon reads it again. */
export function useConfigFile(): Async<ConfigFile> {
  const stores = useStores();
  const [mistake, wait, fields] = [mistakeOf(stores), waitingOf(stores), fieldsOf(stores)];
  const select = useCallback(
    (body: ViewBody): ConfigFile => {
      const mistakes = (body.lists.mistakes ?? []).flatMap((raw) => mistake(raw) ?? []);
      const waiting = (body.lists.waiting ?? []).flatMap((raw) => wait(raw) ?? []);
      const counts = fields(body.fields);
      return {
        mayReload: counts?.mayReload ?? false,
        unread: counts?.unread ?? false,
        mistakes,
        mistakeCount: counts?.mistakeCount ?? mistakes.length,
        waiting,
        waitingCount: counts?.waitingCount ?? waiting.length,
      };
    },
    [mistake, wait, fields],
  );
  return useView(REF, select);
}

/**
 * Has the daemon read config.toml again, and answers whether it applied it; if not, nothing
 * changed, and `useConfigFile` says why. Rejects with a ProblemError.
 */
export function useReloadConfig(): () => Promise<boolean> {
  const { client } = useStores();
  return useMemo(
    () => async () => {
      const path = "/v1/config/reload";
      return (await client.act(path, {}, client.newKey(), ReloadConfigResponse)).applied;
    },
    [client],
  );
}
