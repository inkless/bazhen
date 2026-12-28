import { Button } from "@bazhen/web-ui/Button.tsx";
import { type ApproverState, useTryApprover } from "../../subjects/needs-you.ts";
import { harnessName } from "../agent/agent.ts";
import { ApproverSwitch } from "./ApproverSwitch.tsx";
import { PairFirst } from "./ProgramSheet.tsx";
import { TryOutcome, useTry } from "./ProgramTry.tsx";

const BY = { bazhen_rules: "by Bazhen's rules", user_rules: "by your approver.md" };

/** Claude Code or Codex, asked before the person is while they have it switched on. */
export function Approver({
  approver,
  rules,
  mayAct,
  asksToPair,
}: {
  readonly approver: ApproverState;
  /** The file the person's own rules go in. */
  readonly rules: string;
  readonly mayAct: boolean;
  /** Whether this section is the one that asks the browser to pair. */
  readonly asksToPair: boolean;
}) {
  const { by } = approver;
  return (
    <section className="programs" aria-labelledby="approver-heading">
      <h2 id="approver-heading">Approver</h2>
      <p>
        Asked about each permission request before you are. Its yes or no is your answer, and
        anything else comes to you.
      </p>
      <div className="program-setting">
        <ApproverSwitch approver={approver} mayTurnOn={mayAct} />
        {by !== null && <Rules by={by} approver={approver} rules={rules} mayTry={mayAct} />}
      </div>
      {asksToPair && <PairFirst isSaid />}
    </section>
  );
}

/** Which harness answers and by whose rules, on or off, and a Try of them. */
function Rules({
  by,
  approver: { harness, problem },
  rules,
  mayTry,
}: {
  readonly by: keyof typeof BY;
  readonly approver: ApproverState;
  readonly rules: string;
  readonly mayTry: boolean;
}) {
  const trial = useTry(useTryApprover());
  const name = `${harnessName(harness)}, ${BY[by]}`;
  return (
    <div className="program">
      <h3>{name}</h3>
      {problem !== null && (
        <p role="alert" className="settings-problem">
          {problem}. Requests come to you.
        </p>
      )}
      {by === "bazhen_rules" && (
        <p>
          To use rules of your own, write <code>{rules}</code>. docs/approver.md in Bazhen&apos;s
          repository says how.
        </p>
      )}
      {problem === null && (
        <p>
          Each request is a call to {harness === "codex" ? "Codex" : "Claude"} on your account.
          {mayTry && " Try asks about a sample one."}
          {harness === "codex" && " Codex also reads the AGENTS.md in its home folder."}
        </p>
      )}
      {problem === null && mayTry && (
        <div className="settings-actions">
          <Button
            aria-label={`Try, ${name}`}
            isPending={trial.run === "pending"}
            onPress={trial.start}
          >
            Try
          </Button>
        </div>
      )}
      <TryOutcome run={trial.run} />
    </div>
  );
}
