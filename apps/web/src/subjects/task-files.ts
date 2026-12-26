import { type FolderFile, FolderFiles } from "@bazhen/protocol/web";
import { useCallback, useEffect, useMemo, useState } from "react";
import type { FileContent } from "../store/async.ts";
import { useStores } from "../store/hooks.ts";

export type { FileContent, FolderFile, FolderFiles };

/** Whose folder it is: a task's, or an agent's own. `id` is any the daemon takes for it. */
export type Folder = { readonly of: "task" | "agent"; readonly id: string };

/** What was read, or why it couldn't be, with what had been read before if anything had. */
export type Read<T> =
  | { readonly status: "reading" }
  | { readonly status: "ready"; readonly data: T }
  | { readonly status: "failed"; readonly message: string; readonly data?: T };

/** The most of a file that is read, in bytes. */
const MOST = { text: 1024 * 1024, picture: 10 * 1024 * 1024 };

/** How often a folder's files are listed again while the page is in sight, as nothing tells of a change. */
const PACE_MS = 15_000;

const READING = { status: "reading" } as const;

/** `error` over what `last` had read. */
const failed = <T>(error: unknown, last: Read<T>): Read<T> => ({
  status: "failed",
  message: error instanceof Error ? error.message : "it can't be read",
  ...("data" in last ? { data: last.data } : {}),
});

type Client = ReturnType<typeof useStores>["client"];

/**
 * Calls `ask` every so often while the page is in sight, and each time the daemon is reached again,
 * until what it returns is called.
 */
function keepAsking(client: Client, ask: () => void): () => void {
  const askInSight = () => {
    if (document.visibilityState === "visible") ask();
  };
  const timer = setInterval(askInSight, PACE_MS);
  document.addEventListener("visibilitychange", askInSight);
  const stop = client.onUp(ask);
  return () => {
    clearInterval(timer);
    document.removeEventListener("visibilitychange", askInSight);
    stop();
  };
}

/**
 * The files in the folder: read at once, then every so often while the page is in sight, and
 * each time the daemon is reached again. A list that says the same is the same object.
 */
export function useFolderFiles({ of, id }: Folder): Read<FolderFiles> {
  const { client } = useStores();
  const from = `/v1/${of}s/${encodeURIComponent(id)}/files`;
  const [held, setHeld] = useState<{ from: string; read: Read<FolderFiles> }>({
    from,
    read: READING,
  });
  useEffect(() => {
    let reading = new AbortController();
    const ask = () => {
      reading.abort();
      reading = new AbortController();
      const { signal } = reading;
      const land = (next: (last: Read<FolderFiles>) => Read<FolderFiles>) => {
        if (signal.aborted) return;
        setHeld((last) => {
          const before = last.from === from ? last.read : READING;
          const read = next(before);
          return JSON.stringify(read) === JSON.stringify(before) ? last : { from, read };
        });
      };
      client.get(from, FolderFiles, { signal }).then(
        (data) => land(() => ({ status: "ready", data })),
        (error: unknown) => land((last) => failed(error, last)),
      );
    };
    ask();
    const stop = keepAsking(client, ask);
    return () => {
      stop();
      reading.abort();
    };
  }, [client, from]);
  return held.from === from ? held.read : READING;
}

/** Calls `ask`, which stays the same, at the pace a file that can't be read is asked for again. */
export function useAskingAgain(ask: () => void, isWanted: boolean): void {
  const { client } = useStores();
  useEffect(() => (isWanted ? keepAsking(client, ask) : undefined), [client, ask, isWanted]);
}

/** Reads a file of a folder's list once, but none listed as larger than a picture may be. */
export function useReadFile(): (file: FolderFile, signal: AbortSignal) => Promise<FileContent> {
  const { client } = useStores();
  return useCallback(
    ({ address, bytes }, signal) =>
      bytes > MOST.picture
        ? Promise.resolve({ is: "too-large" })
        : client.file(`/v1/files/${address}`, MOST, { signal }),
    [client],
  );
}

/**
 * What `file` of a folder's list holds, read again once the list says it was written to, and every so
 * often while it can't be read; what was read stands meanwhile. One listed as larger than a picture
 * may be isn't asked for.
 */
export function useFolderFile({ address, bytes, modifiedAt }: FolderFile): Read<FileContent> {
  const { client } = useStores();
  const asked = useMemo(() => ({ address, bytes, modifiedAt }), [address, bytes, modifiedAt]);
  const [held, setHeld] = useState<{ address: string; read: Read<FileContent> } | null>(null);
  useEffect(() => {
    if (asked.bytes > MOST.picture) return undefined;
    let reading = new AbortController();
    let hasFailed = false;
    const ask = () => {
      reading.abort();
      reading = new AbortController();
      const { signal } = reading;
      const land = (next: (last: Read<FileContent>) => Read<FileContent>) => {
        if (signal.aborted) return;
        setHeld((last) => ({
          address: asked.address,
          read: next(last?.address === asked.address ? last.read : READING),
        }));
      };
      hasFailed = false;
      client.file(`/v1/files/${asked.address}`, MOST, { signal }).then(
        (data) => land(() => ({ status: "ready", data })),
        (error: unknown) => {
          if (!signal.aborted) hasFailed = true;
          land((last) => failed(error, last));
        },
      );
    };
    ask();
    const stop = keepAsking(client, () => {
      if (hasFailed) ask();
    });
    return () => {
      stop();
      reading.abort();
    };
  }, [client, asked]);
  if (bytes > MOST.picture) return { status: "ready", data: { is: "too-large" } };
  return held?.address === address ? held.read : READING;
}
