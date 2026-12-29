import {
  type FolderFile,
  FolderFiles,
  Notebook,
  NotebookFile,
  type NotebookFolder,
} from "@bazhen/protocol/web";
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import type { FileContent, Schema } from "../store/async.ts";
import { useStores } from "../store/hooks.ts";
import { KEPT_FOR_MS, VIEWS_KEPT } from "../store/views.ts";

export type { FileContent, FolderFile, FolderFiles, Notebook, NotebookFile, NotebookFolder };

/** Whose folder it is: a task's, or an agent's own. `id` is any the daemon takes for it. */
export type Folder = { readonly of: "task" | "agent"; readonly id: string };

/** What was read, or why it couldn't be, with what had been read before if anything had. */
export type Read<T> =
  /** With `data`, it was read when the person was here before, and may have changed since. */
  | { readonly status: "reading"; readonly data?: T }
  | { readonly status: "ready"; readonly data: T }
  | {
      readonly status: "failed";
      readonly message: string;
      /** The daemon's code for why, where it was the daemon that said no. */
      readonly code?: string;
      readonly data?: T;
    };

/** The most that is drawn as text, in bytes: all of it is laid out at once, which holds the app up. */
export const MOST_AS_TEXT = 1024 * 1024;

/** The most that is read of a web page, in bytes: nearly all of a large one is its pictures. */
export const MOST_OF_A_PAGE = 10 * 1024 * 1024;

/** The most that is read of any other file, in bytes. */
const MOST = { text: MOST_AS_TEXT, picture: 10 * 1024 * 1024 };

/** How often a folder's files are listed again while the page is in sight, as nothing tells of a change. */
const PACE_MS = 15_000;

const READING = { status: "reading" } as const;
const NO_FILES: readonly FolderFile[] = [];

/** The daemon's code for `error`, where it was the daemon that said no. */
function codeOf(error: unknown): { readonly code?: string } {
  const problem: unknown = error instanceof Error && "problem" in error ? error.problem : null;
  if (typeof problem !== "object" || problem === null || !("code" in problem)) return {};
  return typeof problem.code === "string" ? { code: problem.code } : {};
}

/** `error` over what `last` had read. */
export const failed = <T>(error: unknown, last: Read<T>): Read<T> => ({
  status: "failed",
  message: error instanceof Error ? error.message : "it can't be read",
  ...codeOf(error),
  ...("data" in last ? { data: last.data } : {}),
});

type Client = ReturnType<typeof useStores>["client"];

/** Whether what is read is read again every so often, or only when the person comes back to the page. */
type Pace = "often" | "on return";

/**
 * Calls `ask` at `pace` while the page is in sight, and each time the daemon is reached again, until
 * what it returns is called.
 */
export function keepAsking(client: Client, ask: () => void, pace: Pace = "often"): () => void {
  const askInSight = () => {
    if (document.visibilityState === "visible") ask();
  };
  const timer = pace === "often" ? setInterval(askInSight, PACE_MS) : undefined;
  document.addEventListener("visibilitychange", askInSight);
  const stop = client.onUp(ask);
  return () => {
    clearInterval(timer);
    document.removeEventListener("visibilitychange", askInSight);
    stop();
  };
}

/** What was read last, from where, and when. */
type Held<T> = { readonly from: string; readonly read: Read<T>; readonly at: number };

/** What was read last of each place, to be drawn at once as the person comes back to it. */
type Memory<T> = {
  readonly recall: (from: string) => T | undefined;
  readonly note: (from: string, data: T) => void;
};

/** One that holds as many places as views stay open once left, for as long; none once refused. */
function createMemory<T>(client: Client): Memory<T> {
  const last = new Map<string, { readonly data: T; readonly at: number }>();
  client.onUnpaired(() => last.clear());
  return {
    recall(from) {
      const known = last.get(from);
      return known && Date.now() - known.at < KEPT_FOR_MS ? known.data : undefined;
    },
    note(from, data) {
      last.delete(from);
      last.set(from, { data, at: Date.now() });
      const [oldest] = last.keys();
      if (last.size > VIEWS_KEPT && oldest !== undefined) last.delete(oldest);
    },
  };
}

const listings = new WeakMap<Client, Memory<FolderFiles>>();

/** The folders' files as `client` listed them last. */
function listingsOf(client: Client): Memory<FolderFiles> {
  const held = listings.get(client);
  if (held !== undefined) return held;
  const made = createMemory<FolderFiles>(client);
  listings.set(client, made);
  return made;
}

type Asking<T> = {
  readonly isWanted?: boolean;
  readonly pace?: Pace;
  /** Where what is read stays for the next to read it from the same place. */
  readonly memory?: Memory<T>;
};

/** `data` read before, if any was, while it is read again. */
const recalled = <T>(data: T | undefined): Read<T> =>
  data === undefined ? READING : { status: "reading", data };

/** As `useKept`, with what reads it again at once, as after what it says was changed. */
export function useReread<T>(
  from: string,
  schema: Schema<T>,
  { isWanted = true, pace = "often", memory }: Asking<T> = {},
): { held: Held<T>; readAgain: () => void; keep: (data: T) => void } {
  const { client } = useStores();
  const [held, setHeld] = useState<Held<T>>(() => ({
    from,
    read: recalled(memory?.recall(from)),
    at: 0,
  }));
  const asks = useRef<(() => void) | null>(null);
  useEffect(() => {
    if (!isWanted) return undefined;
    let reading = new AbortController();
    const ask = () => {
      reading.abort();
      reading = new AbortController();
      const { signal } = reading;
      const land = (next: (last: Read<T>) => Read<T>) => {
        if (signal.aborted) return;
        setHeld((last) => {
          const before = last.from === from ? last.read : READING;
          const read = next(before);
          return JSON.stringify(read) === JSON.stringify(before)
            ? last
            : { from, read, at: Date.now() };
        });
      };
      client.get(from, schema, { signal }).then(
        (data) => {
          if (!signal.aborted) memory?.note(from, data);
          land(() => ({ status: "ready", data }));
        },
        (error: unknown) => land((last) => failed(error, last)),
      );
    };
    ask();
    asks.current = ask;
    const stop = keepAsking(client, ask, pace);
    return () => {
      asks.current = null;
      stop();
      reading.abort();
    };
  }, [client, from, schema, isWanted, pace, memory]);
  const readAgain = useCallback(() => asks.current?.(), []);
  // The answer to a change says what is there now. It is read again too, in place of a read that is on
  // its way and may have been answered before the change.
  const keep = useCallback(
    (data: T) => {
      setHeld((last) =>
        last.from === from ? { from, read: { status: "ready", data }, at: Date.now() } : last,
      );
      readAgain();
    },
    [from, readAgain],
  );
  return { held, readAgain, keep };
}

/**
 * What the daemon answers at `from`, while it `isWanted`: read at once, then at `pace` while the page is
 * in sight, and each time the daemon is reached again. An answer that says the same is the same object. What was
 * read from elsewhere before stands until there is one.
 */
export const useKept = <T>(from: string, schema: Schema<T>, asking?: Asking<T>): Held<T> =>
  useReread(from, schema, asking).held;

/**
 * The files in the folder, as they are now, and what reads them again at once. Drawn again soon after
 * it was left, it has those it had while they are read.
 */
export function useFolder({ of, id }: Folder): { files: Read<FolderFiles>; readAgain: () => void } {
  const from = `/v1/${of}s/${encodeURIComponent(id)}/files`;
  const { client } = useStores();
  const { held, readAgain } = useReread(from, FolderFiles, { memory: listingsOf(client) });
  return { files: held.from === from ? held.read : READING, readAgain };
}

/** Whether there is something to draw of what is read: what it says, why not, or what it said before. */
export const isDrawable = (read: Read<unknown>): boolean =>
  read.status !== "reading" || read.data !== undefined;

/** The files in the folder, as they are now. */
export const useFolderFiles = (folder: Folder): Read<FolderFiles> => useFolder(folder).files;

/**
 * Every folder of the notebook with its files, and when they were read: each time they come to be
 * wanted, and each time the person comes back to the page meanwhile. The answer is large, so it isn't
 * read every so often.
 */
export const useNotebook = (isWanted = true): { read: Read<Notebook>; at: number } =>
  useKept("/v1/notebook", Notebook, { isWanted, pace: "on return" });

/** The path in the notebook of the file at `address`. */
export const placeOf = ({ address }: Pick<FolderFile, "address">): string =>
  address.split("/").map(unescaped).join("/");

/** `part` of an address with its escapes read, or as it is when they can't be. */
export function unescaped(part: string): string {
  try {
    return decodeURIComponent(part);
  } catch {
    return part;
  }
}

/**
 * The file at `path` in the notebook, with the files beside it, as they are now. Going from one to
 * another of the same folder, what was read of the folder stands meanwhile. Nothing is read unless it
 * `isWanted`.
 */
export function useNotebookFile(path: string, isWanted = true): Read<NotebookFile> {
  const from = addressOf(path);
  const { from: heldFrom, read } = useKept(from, NotebookFile, { isWanted });
  const folder = "data" in read ? read.data?.folder : undefined;
  const beside = useMemo((): Read<NotebookFile> => {
    const file = folder?.files.find((one) => placeOf(one) === path);
    if (folder === undefined || file === undefined) return READING;
    return { status: "ready", data: { address: file.address, folder } };
  }, [folder, path]);
  return heldFrom === from ? read : beside;
}

/** The most folders that are listed to find the files one page takes from elsewhere. */
const MOST_FOLDERS = 10;

const addressOf = (path: string) =>
  `/v1/notebook/${path.split("/").map(encodeURIComponent).join("/")}`;

type Elsewhere = {
  /** What they were looked for by. */
  readonly key: string;
  /** Those there are, each with the path it was asked for by. */
  readonly files: readonly FolderFile[];
  /** The paths whose folders couldn't be listed. */
  readonly unlisted: readonly string[];
};

/** The files at `paths` of the notebook, as the lists of their folders have them. */
async function findElsewhere(
  client: Client,
  paths: readonly string[],
  signal: AbortSignal,
): Promise<Omit<Elsewhere, "key">> {
  const listed = new Map<string, FolderFile>();
  const files: FolderFile[] = [];
  let asked = 0;
  const unlisted: string[] = [];
  for (const path of paths) {
    let file = listed.get(path);
    if (file === undefined && asked < MOST_FOLDERS) {
      asked += 1;
      try {
        const { address, folder } = await client.get(addressOf(path), NotebookFile, { signal });
        for (const one of folder.files) listed.set(placeOf(one), one);
        // It may have been asked for by the path it had before its task was in a project.
        file = folder.files.find((one) => one.address === address);
      } catch (error) {
        if (codeOf(error).code !== "not_found") unlisted.push(path);
      }
      signal.throwIfAborted();
    }
    if (file !== undefined) files.push({ ...file, path });
  }
  return { files, unlisted };
}

/**
 * The files at `paths` of the notebook, for a page that takes them from other folders than its own, and
 * whether all were looked for. One that isn't there is left out, as is one past the most folders. They
 * are looked for again as the person comes back to the page, and every so often while a folder can't
 * be listed; those found before stand meanwhile.
 */
export function useFilesElsewhere(paths: readonly string[]): {
  readonly files: readonly FolderFile[];
  readonly areFound: boolean;
} {
  const { client } = useStores();
  const key = JSON.stringify(paths);
  const isWanted = paths.length > 0;
  const [held, setHeld] = useState<Elsewhere>({ key: "[]", files: [], unlisted: [] });
  const pace: Pace = held.key === key && held.unlisted.length > 0 ? "often" : "on return";
  const latest = useRef(paths);
  useEffect(() => {
    latest.current = paths;
  }, [paths]);
  const reading = useRef(new AbortController());
  const ask = useCallback(() => {
    reading.current.abort();
    reading.current = new AbortController();
    const { signal } = reading.current;
    findElsewhere(client, latest.current, signal).then(
      (found) => {
        setHeld((last) => {
          const kept = last.files.filter(({ path }) => found.unlisted.includes(path));
          const next = { key, ...found, files: [...found.files, ...kept] };
          return JSON.stringify(last) === JSON.stringify(next) ? last : next;
        });
      },
      // Another look has taken its place.
      () => undefined,
    );
  }, [client, key]);
  useEffect(() => {
    if (isWanted) ask();
    return () => reading.current.abort();
  }, [ask, isWanted]);
  useEffect(
    () => (isWanted ? keepAsking(client, ask, pace) : undefined),
    [client, ask, isWanted, pace],
  );
  return { files: isWanted ? held.files : NO_FILES, areFound: !isWanted || held.key === key };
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
 * may be isn't asked for. Where it `isPage`, a web page, more of its text is read.
 */
export function useFolderFile(
  { address, bytes, modifiedAt }: FolderFile,
  isPage: boolean,
): Read<FileContent> {
  const { client } = useStores();
  const asked = useMemo(() => ({ address, bytes, modifiedAt }), [address, bytes, modifiedAt]);
  const [held, setHeld] = useState<{ address: string; read: Read<FileContent> } | null>(null);
  useEffect(() => {
    if (asked.bytes > MOST.picture) return undefined;
    let reading = new AbortController();
    let hasFailed = false;
    const most = isPage ? { ...MOST, text: MOST_OF_A_PAGE } : MOST;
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
      client.file(`/v1/files/${asked.address}`, most, { signal }).then(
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
  }, [client, asked, isPage]);
  if (bytes > MOST.picture) return { status: "ready", data: { is: "too-large" } };
  return held?.address === address ? held.read : READING;
}
