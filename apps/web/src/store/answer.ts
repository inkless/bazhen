import { useCallback, useEffect, useRef, useState } from "react";
import type { Schema } from "../client/http.ts";
import { useStores } from "./hooks.ts";

/** What the daemon answers at a path, or why it can't be read. */
export type Answer<T> =
  | { readonly status: "reading" }
  | { readonly status: "ready"; readonly answer: T }
  | { readonly status: "failed"; readonly error: unknown };

/**
 * What `path` answers, read as this is drawn, as the daemon is reached, and each time `onShown`
 * calls the listener it is given. What was read stands until it is read again, and where that fails.
 * For another path it starts over.
 */
export function useAnswer<T>(
  path: string,
  schema: Schema<T>,
  onShown: (listener: () => void) => () => void,
): { read: Answer<T>; readAgain: () => void } {
  const { client } = useStores();
  const [last, setLast] = useState<{ path: string; read: Answer<T> }>();
  const again = useRef<() => void>(() => undefined);
  useEffect(() => {
    let reading = new AbortController();
    const ask = () => {
      reading.abort();
      reading = new AbortController();
      const { signal } = reading;
      client.get(path, schema, { signal }).then(
        (answer) => {
          if (!signal.aborted) setLast({ path, read: { status: "ready", answer } });
        },
        (error: unknown) => {
          if (signal.aborted) return;
          setLast((was) =>
            was?.path === path && was.read.status === "ready"
              ? was
              : { path, read: { status: "failed", error } },
          );
        },
      );
    };
    ask();
    again.current = () => {
      setLast((was) => (was?.read.status === "ready" ? was : undefined));
      ask();
    };
    const stops = [client.onUp(ask), onShown(ask)];
    return () => {
      again.current = () => undefined;
      for (const stop of stops) stop();
      reading.abort();
    };
  }, [client, path, schema, onShown]);
  return {
    read: last?.path === path ? last.read : { status: "reading" },
    readAgain: useCallback(() => again.current(), []),
  };
}
