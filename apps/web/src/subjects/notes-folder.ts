import { AgentNotesFolder } from "@bazhen/protocol/web";
import { useKept } from "./task-files.ts";

/** The folder an agent keeps its own notes in, as its project and the path there; null for none, or while it isn't known. */
export function useNotesFolder(agentId: string): string | null {
  const from = `/v1/agents/${encodeURIComponent(agentId)}/notes-folder`;
  const { from: heldFrom, read } = useKept(from, AgentNotesFolder);
  return heldFrom === from && "data" in read ? (read.data?.folder ?? null) : null;
}
