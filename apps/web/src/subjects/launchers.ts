import { LaunchersResponse } from "@bazhen/protocol/web";
import { useCallback, useEffect, useRef, useState } from "react";
import { useStores } from "../store/hooks.ts";

/** The launchers `config.toml` names, or why they can't be read. */
export type ReadLaunchers =
  | { readonly status: "reading" }
  | ({ readonly status: "ready" } & LaunchersResponse)
  | { readonly status: "failed"; readonly error: unknown };

const READING: ReadLaunchers = { status: "reading" };

/**
 * The launchers, read once `isWanted`, and again each time the daemon is reached, as it reads its
 * file when it starts. What was read at another `at` isn't given: an agent's start, which moves its
 * generation, changes which launchers a person has started. `readAgain` is for a start refused as
 * its launcher wasn't as it was read; what was read stands until it is read again.
 *
 * A launcher that changes while the page is up keeps the digest it was first read with, until
 * `readAgain`: a press meant for the command it had then is refused, not taken as a yes to one
 * that took its place under the button.
 */
export function useLaunchers(
  isWanted: boolean,
  at: number | null = null,
): { read: ReadLaunchers; readAgain: () => void } {
  const { client } = useStores();
  const [last, setLast] = useState({ at, read: READING });
  const again = useRef<() => void>(() => undefined);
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
      client.get("/v1/launchers", LaunchersResponse, { signal }).then(
        ({ launchers, problem }) => {
          if (signal.aborted) return;
          for (const { name, digest } of launchers) {
            if (digest !== null && !first.has(name)) first.set(name, digest);
          }
          const seen = launchers.map((one) => ({
            ...one,
            digest: first.get(one.name) ?? one.digest,
          }));
          land({ status: "ready", launchers: seen, problem });
        },
        (error: unknown) => land({ status: "failed", error }),
      );
    };
    ask();
    again.current = () => {
      first = new Map();
      ask();
    };
    const stop = client.onUp(ask);
    return () => {
      again.current = () => undefined;
      stop();
      reading.abort();
    };
  }, [client, isWanted, at]);
  const readAgain = useCallback(() => again.current(), []);
  return { read: last.at === at ? last.read : READING, readAgain };
}
