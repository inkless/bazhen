import { StartTextsResponse } from "@bazhen/protocol/web";
import { useCallback, useEffect, useRef, useState } from "react";
import { useStores } from "../store/hooks.ts";

/** What an agent started now would be told, or why it can't be read. */
export type ReadStartTexts =
  | { readonly status: "reading" }
  | { readonly status: "ready"; readonly texts: StartTextsResponse }
  | { readonly status: "failed"; readonly error: unknown };

/**
 * What agents start with, read as this is drawn, as the daemon is reached, and each time `onShown`
 * calls the listener it is given, as the files behind it may have changed. What was read stands
 * until it is read again, and where that fails.
 */
export function useStartTexts(onShown: (listener: () => void) => () => void): {
  read: ReadStartTexts;
  readAgain: () => void;
} {
  const { client } = useStores();
  const [read, setRead] = useState<ReadStartTexts>({ status: "reading" });
  const again = useRef<() => void>(() => undefined);
  useEffect(() => {
    let reading = new AbortController();
    const ask = () => {
      reading.abort();
      reading = new AbortController();
      const { signal } = reading;
      client.get("/v1/presets/texts", StartTextsResponse, { signal }).then(
        (texts) => {
          if (!signal.aborted) setRead({ status: "ready", texts });
        },
        (error: unknown) => {
          if (signal.aborted) return;
          setRead((last) => (last.status === "ready" ? last : { status: "failed", error }));
        },
      );
    };
    ask();
    again.current = () => {
      setRead((last) => (last.status === "ready" ? last : { status: "reading" }));
      ask();
    };
    const stops = [client.onUp(ask), onShown(ask)];
    return () => {
      again.current = () => undefined;
      for (const stop of stops) stop();
      reading.abort();
    };
  }, [client, onShown]);
  return { read, readAgain: useCallback(() => again.current(), []) };
}
