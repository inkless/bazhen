import { NotebookOpened, type OpenedFile, OpenNotebookResponse } from "@bazhen/protocol/web";
import { useCallback, useEffect, useState } from "react";
import { useStores } from "../store/hooks.ts";
import { useKept } from "./task-files.ts";

export type { OpenedFile };

const PATH = "/v1/notebook-opened";
const NONE: readonly OpenedFile[] = [];

/** The pages opened last, on any device. */
export type OpenedLast = {
  /** The last first; undefined until they are read, and none where they can't be. */
  readonly files: readonly OpenedFile[] | undefined;
  /** Forgets every page that was opened, in any project; rejects where it couldn't. */
  readonly clear: () => Promise<void>;
};

/**
 * The pages opened last in `project`, null for those in none and undefined for all, while they are
 * wanted: read then, and again as the person comes back to the page.
 */
export function useOpenedLast(project: string | null | undefined, isWanted: boolean): OpenedLast {
  const { client } = useStores();
  const from =
    project === undefined ? PATH : `${PATH}?project=${encodeURIComponent(project ?? "")}`;
  const held = useKept(from, NotebookOpened, { isWanted, pace: "on return" });
  /** What was read before it was cleared. */
  const [cleared, setCleared] = useState<typeof held>();
  const clear = useCallback(async () => {
    await client.act(`${PATH}/clear`, {}, client.newKey(), NotebookOpened);
    setCleared(held);
  }, [client, held]);
  const { read } = held;
  if (held.from !== from || read.status === "reading") return { files: undefined, clear };
  return { files: cleared === held ? NONE : (read.data?.files ?? NONE), clear };
}

/**
 * Says that the person opened the page at `address` once there is one, and again for each other. It
 * is no matter to them if that fails: the page itself is there.
 */
export function useSaidOpened(address: string | null) {
  const { client } = useStores();
  useEffect(() => {
    if (address === null) return;
    client.act(PATH, { address }, client.newKey(), OpenNotebookResponse).catch(() => undefined);
  }, [client, address]);
}
