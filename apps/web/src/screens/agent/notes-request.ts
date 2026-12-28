import { createElement, useCallback } from "react";
import { failedFor, useToast } from "../../shell/toasts.tsx";
import { AgentLabel } from "../../subjects/agent-name.tsx";
import { refusalOf } from "../../subjects/refusal.ts";
import { failureOf } from "../needs-you/NeedRowView.tsx";

/**
 * What the daemon says of a folder, with the full stop it leaves out. Its first letter stays, as it may
 * be a project's.
 */
const stopped = (said: string) => (said.endsWith(".") ? said : `${said}.`);

/**
 * Asks `set` for the folder of an agent's notes, and calls `onSet` once it is. It gives why the folder
 * is refused, for its field to say, or null once set; any other failure is a toast that names the agent
 * by `called`, and rejects.
 */
export function useSetNotes(
  called: string,
  set: (folder: string | null) => Promise<void>,
  onSet: () => void,
) {
  const { show } = useToast();
  return useCallback(
    async (folder: string | null): Promise<string | null> => {
      try {
        await set(folder);
        onSet();
        return null;
      } catch (error) {
        if (refusalOf(error).code === "invalid_request") return stopped(failureOf(error));
        show(failedFor("Setting its notes' folder", createElement(AgentLabel, { label: called })), {
          failure: true,
          detail: failureOf(error),
        });
        throw error;
      }
    },
    [called, set, onSet, show],
  );
}
