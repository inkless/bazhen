import { createElement, useCallback } from "react";
import { AgentLabel } from "../subjects/agent-name.tsx";
import { useAgentActions } from "../subjects/agent.ts";
import { refusalOf } from "../subjects/refusal.ts";
import { failedFor, useToast } from "./toasts.tsx";

/** Pins an agent, or unpins it; a failure is a toast that names it by `called`. */
export function usePinAgent() {
  const actions = useAgentActions();
  const { show } = useToast();
  return useCallback(
    (id: string, called: string, pinned: boolean) => {
      actions.pin(id, pinned, actions.newKey()).catch((error: unknown) => {
        const whom = createElement(AgentLabel, { label: called });
        const detail = refusalOf(error).message;
        show(failedFor(pinned ? "Pin" : "Unpin", whom), {
          failure: true,
          ...(detail !== undefined && { detail }),
        });
      });
    },
    [actions, show],
  );
}
