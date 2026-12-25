import { createElement, useCallback } from "react";
import { failedFor, useToast } from "../../shell/toasts.tsx";
import { AgentLabel } from "../../subjects/agent-name.tsx";
import { useAgentActions } from "../../subjects/agent.ts";
import { refusalOf } from "../../subjects/refusal.ts";
import { failureOf } from "../needs-you/NeedRowView.tsx";

/**
 * Asks for an agent's new name. It gives why the name is refused, for its field to say, or null
 * once renamed; any other failure is a toast that names the agent by `called`, and rejects.
 */
export function useRenameAgent() {
  const actions = useAgentActions();
  const { show } = useToast();
  return useCallback(
    async (id: string, called: string, name: string): Promise<string | null> => {
      try {
        await actions.rename(id, name, actions.newKey());
        return null;
      } catch (error) {
        if (refusalOf(error).code === "conflict") return failureOf(error);
        show(failedFor("Rename", createElement(AgentLabel, { label: called })), {
          failure: true,
          detail: failureOf(error),
        });
        throw error;
      }
    },
    [actions, show],
  );
}
