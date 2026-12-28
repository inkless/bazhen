import type { ActivityValue, ListedLauncher } from "@bazhen/protocol/web";
import { Button } from "@bazhen/web-ui/Button.tsx";
import { ConfirmDialog } from "@bazhen/web-ui/ConfirmDialog.tsx";
import { useState } from "react";
import { AgentLabel } from "../../subjects/agent-name.tsx";
import { FirstStart, isFirstStart } from "./LauncherWords.tsx";

const BACK = "and it comes back on its conversation.";

/** What a restart ends of what an agent last said it is doing; null where it would end nothing. */
const ENDS: Record<ActivityValue, string | null> = {
  idle: null,
  done: null,
  failed: null,
  limited: null,
  working: `It is at work. What it is doing stops, ${BACK}`,
  needs_approval: `It is at work. What it is doing stops, the permission it asks for goes with it, ${BACK}`,
  waiting_input: `It is at work. What it is doing stops, the question it asks goes with it, ${BACK}`,
  unknown: `Bazhen can't tell whether it is at work. What it may be doing stops, ${BACK}`,
};

/** The same of one that may have said nothing. */
export const endedByRestart = (activity: ActivityValue | null) => ENDS[activity ?? "unknown"];

export type RestartAgentProps = {
  label: string;
  /** What it last said it is doing; null when it has said nothing. */
  activity: ActivityValue | null;
  /** What it is doing goes on without it, on another computer, so a restart ends nothing. */
  isRemote: boolean;
  launcher: ListedLauncher | null;
  isDisabled: boolean;
  /** A restart that asked nothing was refused as something would stop, so it is asked now. */
  isRefused: boolean;
  /** `confirmed` once the person was told what stops. */
  onRestart: (confirmed: boolean) => void;
  /** What a refusal asked was answered, either way. */
  onAnswered: () => void;
};

/** Restarts a running agent: at once when it is idle, asking first when something would stop. */
export function RestartAgent({
  label,
  activity,
  isRemote,
  launcher,
  isDisabled,
  isRefused,
  onRestart,
  onAnswered,
}: RestartAgentProps) {
  const [isAsking, setAsking] = useState(false);
  const [isSent, setSent] = useState(false);
  if (isSent && !isDisabled) setSent(false);
  const ends = isRemote ? null : endedByRestart(activity);
  const restart = (confirmed: boolean) => {
    setSent(true);
    onRestart(confirmed);
  };
  return (
    <>
      <Button
        // Busy rather than disabled, which would drop the focus its question gives back.
        isPending={isSent}
        isDisabled={isDisabled && !isSent}
        onPress={() => (ends === null ? restart(false) : setAsking(true))}
      >
        {ends === null ? "Restart" : "Restart…"}
      </Button>
      <ConfirmDialog
        isDisabled={isDisabled}
        isOpen={isAsking || isRefused}
        onOpenChange={(isOpen) => {
          setAsking(isOpen);
          if (!isOpen) onAnswered();
        }}
        title={
          <>
            Restart <AgentLabel label={label} />?
          </>
        }
        message={
          <>
            {ends ?? ENDS.unknown}
            {isFirstStart(launcher) && (
              <>
                {" "}
                <FirstStart launcher={launcher} action="Restart" />
              </>
            )}
          </>
        }
        confirm="Restart"
        destructive
        onConfirm={() => restart(true)}
      />
    </>
  );
}
