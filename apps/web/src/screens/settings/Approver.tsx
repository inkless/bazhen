import { type ApproverState } from "../../subjects/needs-you.ts";
import { ApproverSwitch } from "./ApproverSwitch.tsx";
import { PairFirst } from "./ProgramSheet.tsx";

/** Claude Code, asked before the person is while they have it switched on. */
export function Approver({
  approver,
  mayAct,
  asksToPair,
}: {
  readonly approver: ApproverState;
  readonly mayAct: boolean;
  /** Whether this section is the one that asks the browser to pair. */
  readonly asksToPair: boolean;
}) {
  return (
    <section className="programs" aria-labelledby="approver-heading">
      <h2 id="approver-heading">Approver</h2>
      <p>
        Asked about each permission request before you are. Its yes or no is your answer, and
        anything else comes to you.
      </p>
      <div className="program-setting">
        <ApproverSwitch approver={approver} mayTurnOn={mayAct} />
      </div>
      {asksToPair && <PairFirst isSaid />}
    </section>
  );
}
