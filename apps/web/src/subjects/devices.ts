import { type Device, DevicesResponse } from "@bazhen/protocol/web";
import { useCallback, useEffect, useRef, useState } from "react";
import { useStores } from "../store/hooks.ts";
import { refusalOf } from "./refusal.ts";

export type { Device };

/** The paired devices as they were last read, the latest used first. */
export interface Devices {
  readonly working: readonly Device[];
  /** Those that must pair again to get in, though nobody removed them. */
  readonly expired: readonly Device[];
  /** The one this browser is. */
  readonly thisDevice: string | null;
}

export interface ReadDevices {
  /** Null until they are first read; kept when a later read fails. */
  readonly devices: Devices | null;
  /** Why the last read failed; `unpaired` when only a paired browser is shown them. */
  readonly failed: "unpaired" | { readonly why: string } | null;
}

const NOT_READ: ReadDevices = { devices: null, failed: null };

/** `read` parted by which can still get in as of now. */
function parted({ devices, thisDevice }: DevicesResponse): Devices {
  const now = Date.now();
  const latest = devices.toSorted((a, b) => Date.parse(b.lastSeenAt) - Date.parse(a.lastSeenAt));
  const works = ({ expiresAt }: Device) => expiresAt === null || Date.parse(expiresAt) > now;
  return {
    working: latest.filter(works),
    expired: latest.filter((device) => !works(device)),
    thisDevice,
  };
}

/** Read as nothing: the list, read again, says what a removal came to. */
const nothing = { parse: () => undefined };

/**
 * The paired devices, read at once, and again as the page comes in sight and as the daemon is reached
 * again, as it is once this browser pairs: nothing tells of a change. `remove` cuts one off, and resolves
 * once they are read again, or rejects with a ProblemError.
 */
export function useDevices(): ReadDevices & { readonly remove: (id: string) => Promise<void> } {
  const { client } = useStores();
  const [read, setRead] = useState(NOT_READ);
  const again = useRef<() => Promise<void>>(() => Promise.resolve());
  useEffect(() => {
    let reading = new AbortController();
    const ask = async () => {
      reading.abort();
      reading = new AbortController();
      const { signal } = reading;
      try {
        const devices = parted(await client.get("/v1/devices", DevicesResponse, { signal }));
        if (!signal.aborted) setRead({ devices, failed: null });
      } catch (error) {
        if (signal.aborted) return;
        if (refusalOf(error).code === "forbidden") {
          setRead({ devices: null, failed: "unpaired" });
          return;
        }
        const why = error instanceof Error ? error.message : String(error);
        setRead((last) => ({ devices: last.devices, failed: { why } }));
      }
    };
    const askNow = () => void ask();
    const askInSight = () => {
      if (document.visibilityState === "visible") askNow();
    };
    again.current = ask;
    askNow();
    document.addEventListener("visibilitychange", askInSight);
    const stop = client.onUp(askNow);
    return () => {
      again.current = () => Promise.resolve();
      document.removeEventListener("visibilitychange", askInSight);
      stop();
      reading.abort();
    };
  }, [client]);
  const remove = useCallback(
    async (id: string) => {
      const path = `/v1/devices/${encodeURIComponent(id)}/revoke`;
      try {
        await client.act(path, {}, client.newKey(), nothing);
      } finally {
        // Also after a failure: its answer may be lost, or another browser have removed it first.
        await again.current();
      }
    },
    [client],
  );
  return { ...read, remove };
}
