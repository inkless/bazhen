import {
  ShellCommandResponse,
  ShellFolder,
  ShellListFields,
  ShellListRow,
  ShellRow,
  ShellsThemeResponse,
  type TuiTheme,
  type ViewBody,
  ViewResponse,
} from "@bazhen/protocol/web";
import { useCallback, useMemo, useSyncExternalStore } from "react";
import type { Async } from "../store/async.ts";
import { useStores, useView } from "../store/hooks.ts";
import { viewRef } from "../store/views.ts";
import { ANOTHER_BUILD_STEPS } from "./connection.ts";
import { fieldsReader, rowReader } from "./rows.ts";
import { inTheme } from "./start-theme.ts";

export type { ShellFolder, ShellListRow, ShellRow };

/** The open shells, agents' among them: the newest, as many as asked for, by folder. */
export interface Shells {
  readonly folders: readonly ShellFolder[];
  readonly shells: readonly ShellListRow[];
  /** How many are open in all, shown or not; null when this build can't read it. */
  readonly shellCount: number | null;
}

const VIEW = "shells";
const shellReader = rowReader(VIEW, ShellListRow);
const countReader = fieldsReader(VIEW, ShellListFields);
const folderReader = rowReader(VIEW, ShellFolder);

/** How many shells the page asks for at first; what reads them by it shares one view. */
export const SHELLS_SHOWN = 100;

/** The open shells, the newest `shown` of them, rendering again on each change; rows keep their identity. */
export function useShells(shown: number): Async<Shells> {
  const stores = useStores();
  const shell = shellReader(stores);
  const folder = folderReader(stores);
  const fields = countReader(stores);
  const select = useCallback(
    (body: ViewBody): Shells => ({
      folders: (body.lists.folders ?? []).flatMap((raw) => folder(raw) ?? []),
      shells: (body.lists.shells ?? []).flatMap((raw) => shell(raw) ?? []),
      shellCount: fields(body.fields)?.shellCount ?? null,
    }),
    [shell, folder, fields],
  );
  return useView(
    useMemo(() => viewRef(VIEW, { shown }), [shown]),
    select,
  );
}

const ONE = "shell";
const oneReader = rowReader(ONE, ShellRow);

const UNREADABLE = {
  code: null,
  message: `This page can't read this shell; Bazhen may be another build. ${ANOTHER_BUILD_STEPS}`,
  retryable: false,
};

/**
 * One shell, open or failed, an agent's or not; null once it is closed, or if
 * none ever had `id`. An `id` no shell could have is an `invalid_request`.
 */
export function useShell(id: string): Async<ShellRow | null> {
  const read = oneReader(useStores());
  const select = useCallback(
    (body: ViewBody) => (body.lists.shell ?? []).flatMap((raw) => read(raw) ?? [])[0],
    [read],
  );
  const live = useView(
    useMemo(() => viewRef(ONE, { id }), [id]),
    select,
  );
  if (live.status === "loading") return live;
  if (live.status === "error") {
    const { code } = live.error;
    if (code === "not_found") return { status: "ready", data: null, stale: false };
    const { error, data } = live;
    return data === undefined ? { status: "error", error } : { status: "error", error, data };
  }
  const { data, stale } = live;
  return data === undefined
    ? { status: "error", error: UNREADABLE }
    : { status: "ready", data, stale };
}

/** A shell as the person saw it: one since restarted refuses what is asked of it. */
export type SeenShell = Pick<ShellListRow, "id" | "generation">;

/** Where and how a shell opens; what is left out is the daemon's to choose. */
export interface HowOpened {
  /** The folder of a standalone one, or else the home folder. */
  readonly cwd?: string;
  /** The agent it opens beside, in that agent's folder, and closes with. */
  readonly linkedAgentId?: string;
  /** The terminal set it starts in; without it, the one this device chose, if any. */
  readonly theme?: TuiTheme;
  /** The size it starts at, until the first view of it gives its own. */
  readonly cols?: number;
  readonly rows?: number;
}

export interface HowClosed {
  /** Records one that is closing as closed, though it may still run. */
  readonly force?: boolean;
  /** The program the person was shown running in it, and chose to end with it. */
  readonly confirmed?: string | null;
}

/**
 * When this page sent each shell's Force close, by id, and what keeps one or forgets it.
 * The rail and the shell's own page read the same times, so they never disagree on how it stands.
 */
export function useCloseTimes() {
  const { closeTimes } = useStores();
  const closedAt = useSyncExternalStore(closeTimes.watch, closeTimes.current);
  return { closedAt, keep: closeTimes.keep, forget: closeTimes.forget };
}

/**
 * The actions on shells, by id, and what takes, lands or drops one. The rail and a shell's own
 * page read the same ones, so a shell takes one action at a time between them.
 */
export function useShellTries() {
  const { shellTries } = useStores();
  const tries = useSyncExternalStore(shellTries.watch, shellTries.current);
  const { take, land, drop } = shellTries;
  return { tries, take, land, drop };
}

/** A read of the `shell` view, which has the folder whole where a list may not. */
const shellRead = {
  parse: (data: unknown) => ShellRow.parse(ViewResponse.parse(data).body.lists.shell?.[0]),
};

/**
 * What the person can do to shells. Each posts once under the key given, which a try again gives
 * again so it can't happen twice, and rejects with a ProblemError; the view says what came of it.
 */
export interface ShellActions {
  newKey(): string;
  /** A shell as it is now, its folder whole; rejects once it is closed. */
  read(id: string): Promise<ShellRow>;
  /** Opens a shell and gives its id. */
  open(key: string, how?: HowOpened): Promise<string>;
  /** Closes a shell; one with a program running that wasn't confirmed is refused as `busy`. */
  close(shell: SeenShell, key: string, how?: HowClosed): Promise<void>;
  /** Names a shell, or takes its name away for null. */
  rename(shell: SeenShell, key: string, name: string | null): Promise<void>;
  /** Draws every running shell in `theme`, and gives how many kept their old colors instead. */
  drawIn(theme: TuiTheme, key: string): Promise<number>;
  /** Puts a new shell in a lost one's place, and gives the new one's id. */
  restart(shell: SeenShell, key: string, retype?: boolean): Promise<string>;
}

export function useShellActions(): ShellActions {
  const { client, startTheme } = useStores();
  return useMemo(() => {
    const post = async (path: string, body: object, key: string) => {
      const done = await client.act(path, body, key, ShellCommandResponse);
      return done.terminalId;
    };
    const command = ({ id }: SeenShell, verb: string) =>
      `/v1/shells/${encodeURIComponent(id)}/${verb}`;
    return {
      newKey: () => client.newKey(),
      read: (id) => client.get(`/v1/views/shell?id=${encodeURIComponent(id)}`, shellRead),
      open: (key, how = {}) => post("/v1/shells", { ...inTheme(startTheme), ...how }, key),
      close: async (shell, key, { force = false, confirmed = null } = {}) => {
        const body = {
          generation: shell.generation,
          ...(force ? { force } : {}),
          ...(confirmed === null ? {} : { confirmedProgram: confirmed }),
        };
        await post(command(shell, "close"), body, key);
      },
      rename: async (shell, key, name) => {
        await post(command(shell, "rename"), { name }, key);
      },
      drawIn: async (theme, key) => {
        const done = await client.act("/v1/shells/theme", { theme }, key, ShellsThemeResponse);
        return done.kept.length;
      },
      restart: (shell, key, retype = false) => {
        const { generation } = shell;
        const body = retype ? { generation, retype } : { generation };
        return post(command(shell, "restart"), body, key);
      },
    };
  }, [client, startTheme]);
}
