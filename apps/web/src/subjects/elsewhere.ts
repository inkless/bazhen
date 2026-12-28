import { HarnessModelsResponse, RemoteSessionsResponse } from "@bazhen/protocol/web";
import { useCallback, useEffect, useRef, useState } from "react";
import { useStores } from "../store/hooks.ts";

/** What another computer answered, and when; or why it couldn't be asked. */
export type Answered<T> =
  | { readonly status: "reading" }
  | { readonly status: "ready"; readonly found: T; readonly readAt: number }
  | { readonly status: "failed"; readonly error: unknown };

export interface Asking<T> {
  readonly read: Answered<T>;
  readonly askAgain: () => void;
}

/** A launcher whose command finds the other computer, with the digest the person was shown. */
export interface Way {
  readonly name: string;
  readonly digest: string;
}

/** How long what is typed is left as it is before it is asked for: each time runs a command. */
const SETTLE_MS = 300;

/** The answer to `path`, asked once it has stood for `settleMs`; nothing is asked for null. */
function useAnswer<T>(
  path: string | null,
  schema: { readonly parse: (data: unknown) => T },
  settleMs: number,
): Asking<T> {
  const { client } = useStores();
  const [answer, setAnswer] = useState<{ path: string; read: Answered<T> } | null>(null);
  const again = useRef<() => void>(() => undefined);
  useEffect(() => {
    if (path === null) return undefined;
    const reading = new AbortController();
    const { signal } = reading;
    const land = (read: Answered<T>) => {
      if (!signal.aborted) setAnswer({ path, read });
    };
    const ask = () =>
      client.get(path, schema, { signal }).then(
        (found) => land({ status: "ready", found, readAt: Date.now() }),
        (error: unknown) => land({ status: "failed", error }),
      );
    again.current = () => void ask();
    const timer = setTimeout(() => void ask(), settleMs);
    return () => {
      again.current = () => undefined;
      reading.abort();
      clearTimeout(timer);
    };
  }, [client, path, schema, settleMs]);
  const askAgain = useCallback(() => {
    setAnswer(null);
    again.current();
  }, []);
  return {
    read: answer !== null && answer.path === path ? answer.read : { status: "reading" },
    askAgain,
  };
}

const pathOf = ({ name, digest }: Way, what: string, asked: Readonly<Record<string, string>>) =>
  `/v1/launchers/${encodeURIComponent(name)}/${what}?${new URLSearchParams({ ...asked, digest }).toString()}`;

/** The sessions on the computer `way` leads to whose titles have the words of `search`. */
export const useRemoteSessions = (way: Way | null, search: string, settleMs = SETTLE_MS) =>
  useAnswer(
    way && pathOf(way, "sessions", search === "" ? {} : { search }),
    RemoteSessionsResponse,
    search === "" ? 0 : settleMs,
  );

/** The models a new session may start on in `folder` there. */
export const useRemoteModels = (way: Way | null, folder: string, settleMs = SETTLE_MS) =>
  useAnswer(way && pathOf(way, "models", { folder }), HarnessModelsResponse, settleMs);
