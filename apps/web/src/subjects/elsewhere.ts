import {
  HarnessModelsResponse,
  LauncherConnection,
  RemoteSessionsResponse,
} from "@bazhen/protocol/web";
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

/** How opening the way to another computer goes, as far as this page follows it. */
export type Connecting =
  /** `asking`: whether it is being opened already isn't known yet. */
  | { readonly state: "asking" | "idle" | "connected" }
  | { readonly state: "connecting"; readonly forSeconds: number }
  /** `why` is the daemon's word for it; null once the daemon knows nothing of it any more. */
  | { readonly state: "failed"; readonly why: string | null }
  | { readonly state: "refused"; readonly error: unknown };

/** How long lies between two asks how far it is. */
const PACE_MS = 1000;

const pause = (signal: AbortSignal) =>
  new Promise<void>((resolve) => {
    const timer = setTimeout(resolve, PACE_MS);
    signal.addEventListener("abort", () => {
      clearTimeout(timer);
      resolve();
    });
  });

/**
 * Opens the way to the computer `way` leads to, once `connect` is called, and follows it to its
 * end. One that is being opened already, as from another page, is followed from the start.
 * The daemon goes on when this page follows it no more. `onConnected` is told once it is open, and
 * `onRefused` where the daemon didn't begin.
 */
export function useConnecting(
  way: Way | null,
  hears: { readonly onConnected: () => void; readonly onRefused: () => void },
) {
  const { client } = useStores();
  const [now, setNow] = useState<Connecting>({ state: "asking" });
  const following = useRef(new AbortController());
  const told = useRef(hears);
  useEffect(() => {
    told.current = hears;
  });
  const name = way?.name;
  const path = name === undefined ? null : `/v1/launchers/${encodeURIComponent(name)}/connect`;

  const follow = useCallback(
    async (at: string, begin: (signal: AbortSignal) => Promise<LauncherConnection>) => {
      following.current.abort();
      following.current = new AbortController();
      const { signal } = following.current;
      let found = await begin(signal);
      while (!signal.aborted && found.state === "connecting") {
        setNow({ state: "connecting", forSeconds: found.forSeconds ?? 0 });
        await pause(signal);
        if (signal.aborted) return;
        // One ask that fails, as while the daemon restarts, says nothing of the connecting.
        const last = found;
        found = await client.get(at, LauncherConnection, { signal }).catch(() => last);
      }
      if (signal.aborted) return;
      if (found.state === "connected") {
        setNow({ state: "connected" });
        told.current.onConnected();
      } else {
        setNow({ state: "failed", why: found.why ?? null });
      }
    },
    [client],
  );

  useEffect(() => {
    if (path === null) return undefined;
    const looking = new AbortController();
    const { signal } = looking;
    client.get(path, LauncherConnection, { signal }).then(
      (found) => {
        if (signal.aborted) return;
        if (found.state === "connecting") void follow(path, () => Promise.resolve(found));
        else setNow({ state: "idle" });
      },
      () => {
        if (!signal.aborted) setNow({ state: "idle" });
      },
    );
    return () => {
      looking.abort();
      following.current.abort();
      setNow({ state: "asking" });
    };
  }, [client, path, follow]);

  return {
    now,
    connect: () => {
      if (way === null || path === null) return;
      setNow({ state: "connecting", forSeconds: 0 });
      const asked = client.act(path, { digest: way.digest }, client.newKey(), LauncherConnection);
      follow(path, () => asked).catch((error: unknown) => {
        setNow({ state: "refused", error });
        told.current.onRefused();
      });
    },
  };
}
