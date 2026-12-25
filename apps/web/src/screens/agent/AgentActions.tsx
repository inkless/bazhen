import type { AgentCommand, ListedLauncher } from "@bazhen/protocol/web";
import { Button } from "@bazhen/web-ui/Button.tsx";
import { ConfirmDialog } from "@bazhen/web-ui/ConfirmDialog.tsx";
import { AgentLabel, atName } from "../../subjects/agent-name.tsx";
import type { SeenLauncher } from "../../subjects/agent.ts";
import { CloseAgent, type CloseAgentProps } from "./CloseAgent.tsx";
import { FirstStart, isFirstStart } from "./LauncherWords.tsx";

export type AgentActionsProps = Pick<
  CloseAgentProps,
  "agent" | "shells" | "unlisted" | "found" | "onClose"
> & {
  /** What the daemon would take for it now: only these are offered. */
  commands: readonly AgentCommand[];
  /** The launcher it starts through, as `config.toml` has it now; null for none, or one unread. */
  launcher: ListedLauncher | null;
  /** Its launcher is being read, so it isn't started before that can be shown. */
  isReadingLauncher: boolean;
  /** Why its launcher couldn't be read, so what a start runs isn't shown; null when it could. */
  launcherUnread: string | null;
  /** Whether its harness can pick its last session up again. */
  resumable: boolean;
  /** One is on its way, so none can be sent until the agent has moved. */
  pending: boolean;
  /** A close was refused because the process holding its terminal couldn't be shown ended. */
  closeUnconfirmed: boolean;
  onRespawn: (launcher: SeenLauncher) => void;
  onRelaunch: (launcher: SeenLauncher, fresh: boolean) => void;
  onForceClose: () => void;
};

/** The buttons under an agent's facts. */
export function AgentActions({
  agent,
  shells,
  unlisted,
  found,
  commands,
  launcher,
  isReadingLauncher,
  launcherUnread,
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
  const seen = launcher?.digest ?? null;
  return (
    <div className="agent-actions">
      {commands.includes("respawn") && (
        <Button isDisabled={pending || isReadingLauncher} onPress={() => onRespawn(seen)}>
          Respawn
        </Button>
      )}
      {commands.includes("relaunch") && (
        <ConfirmDialog
          key={String(resumable)}
          isDisabled={pending || isReadingLauncher}
          trigger="Relaunch…"
          title={
            <>
              Relaunch <AgentLabel label={atName(agent.name)} />?
            </>
          }
          message={
            <>
              {resumable
                ? "Its session starts again in a new terminal."
                : "It starts a new session. Its last one can't be resumed, so its conversation isn't carried over."}
              {isFirstStart(launcher) && (
                <>
                  {" "}
                  <FirstStart launcher={launcher} action="Relaunch" />
                </>
              )}
            </>
          }
          confirm={resumable ? "Relaunch" : "Relaunch fresh"}
          onConfirm={() => onRelaunch(seen, !resumable)}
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
          title={
            <>
              Force close <AgentLabel label={atName(agent.name)} />?
            </>
          }
          message="Bazhen can't show that the process holding its terminal has ended. It is recorded closed, and that process may still be running it."
          confirm="Force close"
          destructive
          onConfirm={onForceClose}
        />
      )}
      {(commands.includes("respawn") || commands.includes("relaunch")) &&
        launcherUnread !== null && (
          <p className="agent-note agent-launcher">Couldn't read its launcher: {launcherUnread}</p>
        )}
      {commands.includes("respawn") && isFirstStart(launcher) && (
        <p className="agent-note agent-launcher">
          <FirstStart launcher={launcher} action="Respawn" />
        </p>
      )}
    </div>
  );
}
