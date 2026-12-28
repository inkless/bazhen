import { AgentNotesFolder } from "@bazhen/protocol/web";
import { useCallback } from "react";
import { useStores } from "../store/hooks.ts";
import { useReread } from "./task-files.ts";

/**
 * The folder an agent keeps its own notes in, null while it isn't known, and what sets it: to a
 * project and a folder in it, or to null for its preset's or none.
 */
export function useNotesFolder(agentId: string) {
  const from = `/v1/agents/${encodeURIComponent(agentId)}/notes-folder`;
  const { client } = useStores();
  const { held, keep } = useReread(from, AgentNotesFolder);
  const set = useCallback(
    async (folder: string | null) => {
      keep(await client.act(from, { folder }, client.newKey(), AgentNotesFolder));
    },
    [client, from, keep],
  );
  const { read } = held;
  const notes = held.from === from && "data" in read ? (read.data ?? null) : null;
  return { notes, set };
}
