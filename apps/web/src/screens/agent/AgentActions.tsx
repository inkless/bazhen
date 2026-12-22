import type { AgentCommand } from "@bazhen/protocol/web";
import { Button } from "@bazhen/web-ui/Button.tsx";
import { ConfirmDialog } from "@bazhen/web-ui/ConfirmDialog.tsx";
import { CloseAgent, type CloseAgentProps } from "./CloseAgent.tsx";

export type AgentActionsProps = Pick<
  CloseAgentProps,
  "agent" | "shells" | "unlisted" | "found" | "onClose"
> & {
  /** What the daemon would take for it now: only these are offered. */
  commands: readonly AgentCommand[];
  /** Whether its harness can pick its last session up again. */
  resumable: boolean;
  /** One is on its way, so none can be sent until the agent has moved. */
  pending: boolean;
  /** A close was refused because the process holding its terminal couldn't be shown ended. */
  closeUnconfirmed: boolean;
  onRespawn: () => void;
  onRelaunch: (fresh: boolean) => void;
  onForceClose: () => void;
};

/** The buttons under an agent's facts. */
export function AgentActions({
  agent,
  shells,
  unlisted,
  found,
  commands,
  resumable,
  pending,
  closeUnconfirmed,
  onRespawn,
  onRelaunch,
  onClose,
  onForceClose,
}: AgentActionsProps) {
  const closable = commands.includes("close");
  if (!closable && !commands.includes("respawn") && !commands.includes("relaunch")) return null;
  return (
    <div className="agent-actions">
      {commands.includes("respawn") && (
        <Button isDisabled={pending} onPress={onRespawn}>
          Respawn
        </Button>
      )}
      {commands.includes("relaunch") && (
        <ConfirmDialog
          key={String(resumable)}
          isDisabled={pending}
          trigger="Relaunch…"
          title={`Relaunch ${agent.name}?`}
          message={
            resumable
              ? "Its session starts again in a new terminal."
              : "It starts a new session. Its last one can't be resumed, so its conversation isn't carried over."
          }
          confirm={resumable ? "Relaunch" : "Relaunch fresh"}
          onConfirm={() => onRelaunch(!resumable)}
        />
      )}
      {closable && (
        <CloseAgent
          agent={agent}
          shells={shells}
          unlisted={unlisted}
          found={found}
          isDisabled={pending}
          onClose={onClose}
        />
      )}
      {closable && closeUnconfirmed && (
        <ConfirmDialog
          isDisabled={pending}
          trigger="Force close…"
          title={`Force close ${agent.name}?`}
          message="Bazhen can't show that the process holding its terminal has ended. It is recorded closed, and that process may still be running it."
          confirm="Force close"
          destructive
          onConfirm={onForceClose}
        />
      )}
    </div>
  );
}
