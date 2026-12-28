import { Switch } from "@bazhen/web-ui/Switch.tsx";
import { useState } from "react";
import { type ApproverState, useSwitchApprover } from "../../subjects/needs-you.ts";
import { refusalOf } from "../../subjects/refusal.ts";
import { messageOf } from "./program-words.ts";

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
 * The switch of the person's approver. It draws what the daemon says, never what was only pressed.
 */
export function ApproverSwitch({ approver }: { readonly approver: ApproverState }) {
  const { isOn } = approver;
  const switchTo = useSwitchApprover();
  const [failure, setFailure] = useState<Failure | null>(null);
  const press = (on: boolean) => {
    setFailure(null);
    switchTo(on).catch((error: unknown) => setFailure({ on, error }));
  };
  return (
    <>
      <Switch label="Use the approver" isSelected={isOn} onChange={press} />
      {failure !== null && failure.on !== isOn && (
        <p role="alert" className="settings-problem">
          {failed(failure)}
        </p>
      )}
    </>
  );
}
