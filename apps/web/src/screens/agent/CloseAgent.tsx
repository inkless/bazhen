import type { AgentState, BusyShell, TerminalState } from "@bazhen/protocol/web";
import { Checkbox } from "@bazhen/web-ui/Checkbox.tsx";
import { ConfirmDialog } from "@bazhen/web-ui/ConfirmDialog.tsx";
import { useState } from "react";
import { AgentLabel } from "../../subjects/agent-name.tsx";

/** A shell opened from the agent, which closes with it unless kept. */
export type LinkedShell = {
  id: string;
  label: string;
  state: TerminalState;
  /** What runs in it, or null at its prompt. */
  program: string | null;
};

/** What a close was confirmed with: only the programs the dialog showed may be ended by it. */
export type CloseRequest = {
  keepShells: string[];
  confirmedBusy: BusyShell[];
};

export type CloseAgentProps = {
  agent: { label: string; state: AgentState };
  shells: readonly LinkedShell[];
  /** How many more it has than `shells` lists. */
  unlisted: number;
  /** What refused closes found running that they didn't confirm, in any of its shells. */
  found: readonly BusyShell[];
  /** Its session is on another computer, and stays there. */
  isRemote: boolean;
  isDisabled: boolean;
  onClose: (request: CloseRequest) => void;
};

/**
 * Closes an agent, asking first and naming the shells that close with it, each of which can be
 * kept. It confirms what ran in them as the dialog opened, and what a refused close found, so a program started since is refused
 * by the daemon rather than ended unseen. A lost agent, whose terminal is gone, is removed.
 */
export function CloseAgent({
  agent,
  shells,
  unlisted,
  found,
  isRemote,
  isDisabled,
  onClose,
}: CloseAgentProps) {
  const [keep, setKeep] = useState<ReadonlySet<string>>(new Set());
  const [shown, setShown] = useState<ReadonlyMap<string, string>>(new Map());
  const [others, setOthers] = useState<readonly string[]>([]);
  const removing = agent.state === "lost";
  const opened = () => {
    setKeep(new Set());
    setShown(
      new Map([
        ...shells.flatMap((s) => (s.program === null ? [] : [[s.id, s.program] as const])),
        ...found.map((b) => [b.terminalId, b.program] as const),
      ]),
    );
    setOthers(
      found.filter((b) => !shells.some((s) => s.id === b.terminalId)).map((b) => b.program),
    );
  };
  const close = () =>
    onClose({
      keepShells: shells.filter((s) => keep.has(s.id) && s.state === "running").map((s) => s.id),
      confirmedBusy: [...shown]
        .filter(([terminalId]) => !keep.has(terminalId))
        .map(([terminalId, program]) => ({ terminalId, program })),
    });
  const toggle = (id: string) =>
    setKeep((was) => {
      const next = new Set(was);
      if (!next.delete(id)) next.add(id);
      return next;
    });

  return (
    <ConfirmDialog
      // A dialog left open while the agent is lost must not go on to confirm what it no longer says.
      key={String(removing)}
      isDisabled={isDisabled}
      trigger={removing ? "Remove…" : "Close…"}
      title={
        <>
          {removing ? "Remove" : "Close"} <AgentLabel label={agent.label} />?
        </>
      }
      confirm={removing ? "Remove" : "Close agent"}
      destructive
      onOpen={opened}
      onConfirm={close}
      message={
        <>
          <p>
            {removing
              ? "Its terminal is already gone. This takes it off the fleet."
              : isRemote
                ? "Its terminal here ends. Its session stays on the other computer, and what it is doing there goes on."
                : "Its process and its terminal end, and messages still on their way to it are dropped."}
          </p>
          {shells.length > 0 && (
            <fieldset className="agent-close-shells">
              <legend>Its shells close too, unless kept</legend>
              {shells.map((shell) => (
                <Checkbox
                  key={shell.id}
                  isSelected={keep.has(shell.id)}
                  isDisabled={shell.state !== "running"}
                  onChange={() => toggle(shell.id)}
                >
                  {`Keep ${shell.label}`}
                  {shown.has(shell.id) && ` (${shown.get(shell.id)} is running)`}
                </Checkbox>
              ))}
            </fieldset>
          )}
          {unlisted > 0 && <p>{`${unlisted} more of its shells close too.`}</p>}
          {others.length > 0 && (
            <p className="agent-close-others">
              {`Running in shells not listed here, and ending with them: ${others.join(", ")}.`}
            </p>
          )}
        </>
      }
    />
  );
}
