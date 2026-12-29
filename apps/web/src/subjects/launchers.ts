import { EnvRefreshResponse, LaunchersResponse } from "@bazhen/protocol/web";
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { useStores } from "../store/hooks.ts";

/** The launchers `config.toml` names, or why they can't be read. */
export type ReadLaunchers =
  | { readonly status: "reading" }
  | ({ readonly status: "ready" } & LaunchersResponse)
  | { readonly status: "failed"; readonly error: unknown };

const READING: ReadLaunchers = { status: "reading" };

/**
 * The launchers, read once `isWanted`, and again each time the daemon is reached, as it may have
 * read its file again. What was read at another `at` isn't given: an agent's start, which moves its
 * generation, changes which launchers a person has started. `readAgain` is for a start refused as
 * its launcher wasn't as it was read; what was read stands until it is read again. `untilReadAgain`
 * does the same, for who waits for it.
 *
 * A launcher that changes while the page is up keeps the digest it was first read with, until
 * `readAgain`: a press meant for the command it had then is refused, not taken as a yes to one
 * that took its place under the button.
 */
export function useLaunchers(
  isWanted: boolean,
  at: number | null = null,
): { read: ReadLaunchers; readAgain: () => void; untilReadAgain: () => Promise<void> } {
  const { client } = useStores();
  const [last, setLast] = useState({ at, read: READING });
  const again = useRef<() => Promise<void>>(() => Promise.resolve());
  useEffect(() => {
    if (!isWanted) return undefined;
    let reading = new AbortController();
    let first = new Map<string, string>();
    const ask = () => {
      reading.abort();
      reading = new AbortController();
      const { signal } = reading;
      const land = (read: ReadLaunchers) => {
        if (!signal.aborted) setLast({ at, read });
      };
      return client.get("/v1/launchers", LaunchersResponse, { signal }).then(
        ({ launchers, ...rest }) => {
          if (signal.aborted) return;
          for (const { name, digest } of launchers) {
            if (digest !== null && !first.has(name)) first.set(name, digest);
          }
          const seen = launchers.map((one) => ({
            ...one,
            digest: first.get(one.name) ?? one.digest,
          }));
          land({ status: "ready", launchers: seen, ...rest });
        },
        (error: unknown) => land({ status: "failed", error }),
      );
    };
    void ask();
    again.current = () => {
      first = new Map();
      return ask();
    };
    const stop = client.onUp(() => void ask());
    return () => {
      again.current = () => Promise.resolve();
      stop();
      reading.abort();
    };
  }, [client, isWanted, at]);
  const untilReadAgain = useCallback(() => again.current(), []);
  const readAgain = useCallback(() => void untilReadAgain(), [untilReadAgain]);
  return { read: last.at === at ? last.read : READING, readAgain, untilReadAgain };
}

/**
 * Has the daemon ask the login shell again where programs are, and look for them there. It rejects
 * where the shell gave no answer, with the daemon's words for why.
 */
export function useLookAgain(): () => Promise<void> {
  const { client } = useStores();
  return useMemo(
    () => async () => {
      await client.act("/v1/daemon/env/ask", {}, client.newKey(), EnvRefreshResponse);
    },
    [client],
  );
}
