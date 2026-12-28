import { NotebookLevel, type NotebookRow } from "@bazhen/protocol/web";
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { useStores } from "../store/hooks.ts";
import { failed, keepAsking, type Read } from "./task-files.ts";

export type { NotebookLevel, NotebookRow };

/** What was read of each folder, by its path in the notebook, and what reads on in one. */
export interface Levels {
  readonly levels: ReadonlyMap<string, Read<NotebookLevel>>;
  /** Shows the next part of the folder at `path` too. */
  readonly showMore: (path: string) => void;
}

const levelPath = (at: string, after: string | null) =>
  `/v1/notebook-level?${new URLSearchParams({ at, ...(after === null ? {} : { after }) }).toString()}`;

type Client = ReturnType<typeof useStores>["client"];

/** The first `parts` parts of the folder at `at`, as one. */
async function readLevel(client: Client, at: string, parts: number, signal: AbortSignal) {
  let level = await client.get(levelPath(at, null), NotebookLevel, { signal });
  const rows = [...level.rows];
  for (let read = 1; read < parts && level.next !== null; read += 1) {
    // Each part is asked for by the last name of the one before it.
    level = await client.get(levelPath(at, level.next), NotebookLevel, { signal });
    rows.push(...level.rows);
  }
  return { ...level, rows };
}

const READING = { status: "reading" } as const;

/**
 * What is directly in each of the folders at `wanted`, paths in the notebook: read at once, then
 * every so often while the page is in sight. What was read of one stands once it isn't wanted, for
 * when it is again.
 */
export function useLevels(wanted: readonly string[]): Levels {
  const { client } = useStores();
  const [levels, setLevels] = useState<ReadonlyMap<string, Read<NotebookLevel>>>(new Map());
  const [reading] = useState(() => new Map<string, AbortController>());
  const [parts] = useState(() => new Map<string, number>());
  const ask = useCallback(
    (path: string) => {
      reading.get(path)?.abort();
      const turn = new AbortController();
      reading.set(path, turn);
      const land = (next: (last: Read<NotebookLevel>) => Read<NotebookLevel>) => {
        if (turn.signal.aborted) return;
        setLevels((all) => {
          const last = all.get(path) ?? READING;
          const now = next(last);
          return JSON.stringify(now) === JSON.stringify(last) ? all : new Map(all).set(path, now);
        });
      };
      readLevel(client, path, parts.get(path) ?? 1, turn.signal).then(
        (data) => land(() => ({ status: "ready", data })),
        (error: unknown) => land((last) => failed(error, last)),
      );
    },
    [client, reading, parts],
  );
  // The same while the same are wanted, as they may be named anew each time.
  const key = JSON.stringify(wanted);
  const paths: readonly string[] = useMemo(() => JSON.parse(key), [key]);
  const latest = useRef(paths);
  const [readFor, setReadFor] = useState(paths);
  if (readFor !== paths) {
    setReadFor(paths);
    // Why one couldn't be read says nothing once it is wanted again.
    const isStale = (path: string) =>
      levels.get(path)?.status === "failed" && !paths.includes(path);
    if ([...levels.keys()].some(isStale)) {
      setLevels(new Map([...levels].filter(([path]) => !isStale(path))));
    }
  }
  useEffect(() => {
    latest.current = paths;
    for (const [path, turn] of reading) {
      if (paths.includes(path)) continue;
      turn.abort();
      reading.delete(path);
    }
    for (const path of paths) if (!reading.has(path)) ask(path);
  }, [paths, ask, reading]);
  useEffect(() => {
    const stop = keepAsking(client, () => {
      for (const path of latest.current) ask(path);
    });
    return () => {
      stop();
      for (const turn of reading.values()) turn.abort();
      reading.clear();
    };
  }, [client, ask, reading]);
  const showMore = useCallback(
    (path: string) => {
      parts.set(path, (parts.get(path) ?? 1) + 1);
      ask(path);
    },
    [ask, parts],
  );
  return useMemo(() => ({ levels, showMore }), [levels, showMore]);
}
