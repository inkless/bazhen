import { SegmentedControl } from "@bazhen/web-ui/SegmentedControl.tsx";
import { useId, useState } from "react";
import { type ApproverState, useSwitchApprover } from "../../subjects/needs-you.ts";
import { refusalOf } from "../../subjects/refusal.ts";
import { messageOf } from "./program-words.ts";

/** What the switch needs said under it, if anything. */
function noteOf({ isOn, isConfirmed }: ApproverState, mayTurnOn: boolean): string | null {
  if (isOn && !isConfirmed) return "No script is confirmed, so nothing is answered.";
  if (mayTurnOn) return null;
  return isOn
    ? "Once off, only a paired browser can turn it on again."
    : "Only a paired browser can turn the approver on.";
}

/** A press that failed: what it asked for, and the error it failed with. */
interface Failure {
  readonly on: boolean;
  readonly error: unknown;
}

/** Why the approver isn't as a press asked, or that nobody knows: a lost answer has no code. */
function failed({ on, error }: Failure): string {
  const said =
    typeof refusalOf(error).code === "string"
      ? `The approver is still ${on ? "off" : "on"}`
      : `It isn't known whether the approver went ${on ? "on" : "off"}`;
  return `${said}: ${messageOf(error)}`;
}

/**
 * The switch of the person's approver. It draws what the daemon says, never what was only pressed,
 * and any browser may turn it off.
 */
export function ApproverSwitch({
  approver,
  mayTurnOn,
}: {
  readonly approver: ApproverState;
  readonly mayTurnOn: boolean;
}) {
  const id = useId();
  const { isOn } = approver;
  const switchTo = useSwitchApprover();
  const [failure, setFailure] = useState<Failure | null>(null);
  const press = (on: boolean) => {
    setFailure(null);
    switchTo(on).catch((error: unknown) => setFailure({ on, error }));
  };
  const note = noteOf(approver, mayTurnOn);
  return (
    <>
      <SegmentedControl
        mode="radio"
        label="Approver"
        {...(note === null ? {} : { describedBy: id })}
        items={[
          { id: "off", label: "Off" },
          { id: "on", label: "On", isDisabled: !mayTurnOn && !isOn },
        ]}
        selected={isOn ? "on" : "off"}
        onSelect={(choice) => press(choice === "on")}
      />
      {note !== null && <p id={id}>{note}</p>}
      {failure !== null && failure.on !== isOn && (
        <p role="alert" className="settings-problem">
          {failed(failure)}
        </p>
      )}
    </>
  );
}
