import {
  ProjectCommandResponse,
  ProjectRow as Row,
  type ViewBody,
  ViewResponse,
} from "@bazhen/protocol/web";
import { useCallback, useEffect, useMemo, useState } from "react";
import type { Async } from "../store/async.ts";
import { useStores, useView } from "../store/hooks.ts";
import { viewRef } from "../store/views.ts";
import { rowReader } from "./rows.ts";

/** A project, or No project in its place among them, whose name and folder are empty. */
export type ProjectRow = Pick<Row, "id" | "name" | "folder">;

const VIEW = "work.projects";
const reader = rowReader(VIEW, Row);
const REF = viewRef(VIEW, {});

/** The person's projects and No project, in the order they keep them in, whether or not they have agents. */
export function useProjectRows(): Async<readonly ProjectRow[]> {
  const read = reader(useStores());
  const select = useCallback(
    (body: ViewBody) => (body.lists.projects ?? []).flatMap((raw) => read(raw) ?? []),
    [read],
  );
  return useView(REF, select);
}

/** A project to make, with the letters its tasks' short ids start with; the daemon's pick if none. */
export interface NewProject extends Pick<ProjectRow, "name" | "folder"> {
  readonly prefix?: string;
}

/** Making and moving projects. Each posts once under the key given, and rejects with a ProblemError. */
export interface ProjectActions {
  newKey(): string;
  make(project: NewProject, key: string): Promise<ProjectRow>;
  /** Puts the project of `id` before the one of `before`, or last, in the person's order. */
  move(id: string, before: string | null, key: string): Promise<void>;
}

export function useProjectActions(): ProjectActions {
  const { client } = useStores();
  return useMemo(
    () => ({
      newKey: () => client.newKey(),
      make: async (project, key) => {
        const made = await client.act("/v1/projects", project, key, ProjectCommandResponse);
        return { id: made.projectId, name: made.name, folder: made.folder };
      },
      move: async (id, before, key) => {
        const asked = before === null ? {} : { before };
        await client.act(`/v1/projects/${id}/move`, asked, key, ProjectCommandResponse);
      },
    }),
    [client],
  );
}

/** How long a name is left as it is before its letters are asked for. */
const SETTLE_MS = 300;

const prefixRead = {
  parse: (data: unknown) => {
    const { prefix } = ViewResponse.parse(data).body.fields;
    return typeof prefix === "string" ? prefix : "";
  },
};

/** The letters the daemon would give a project, and whether they are for the name asked about. */
export interface SuggestedLetters {
  readonly letters: string;
  readonly isOfName: boolean;
  /** Asks for them again, as when they were taken since. */
  readonly askAgain: () => void;
}

/**
 * The letters a project of `name` would be given for its short ids, once it has stood for
 * `settleMs`. Until then, or if they can't be read, they are those of the name before.
 */
export function useSuggestedLetters(name: string, settleMs = SETTLE_MS): SuggestedLetters {
  const { client } = useStores();
  const [round, setRound] = useState(0);
  const [answer, setAnswer] = useState({ name: "", letters: "", round });
  const askAgain = useCallback(() => setRound((rounds) => rounds + 1), []);
  useEffect(() => {
    if (name === "") return undefined;
    const read = new AbortController();
    const timer = setTimeout(() => {
      const path = `/v1/views/work.prefix?name=${encodeURIComponent(name)}`;
      client.get(path, prefixRead, { signal: read.signal }).then(
        (letters) => {
          if (!read.signal.aborted) setAnswer({ name, letters, round });
        },
        // A project made without them gets its letters with its first task.
        () => undefined,
      );
    }, settleMs);
    return () => {
      clearTimeout(timer);
      read.abort();
    };
  }, [client, name, round, settleMs]);
  if (name === "") return { letters: "", isOfName: false, askAgain };
  const { letters } = answer;
  const isOfName = answer.name === name && answer.round === round && letters !== "";
  return { letters, isOfName, askAgain };
}
