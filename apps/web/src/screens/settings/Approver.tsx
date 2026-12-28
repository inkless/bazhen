import { Button } from "@bazhen/web-ui/Button.tsx";
import { type ApproverState, useTryApprover } from "../../subjects/needs-you.ts";
import { harnessName } from "../agent/agent.ts";
import { ApproverSwitch } from "./ApproverSwitch.tsx";
import { TryOutcome, useTry } from "./ProgramTry.tsx";

const BY = { bazhen_rules: "by Bazhen's rules", user_rules: "by your approver.md" };

/** Claude Code or Codex, asked before the person is while they have it switched on. */
export function Approver({
  approver,
  rules,
}: {
  readonly approver: ApproverState;
  /** The file the person's own rules go in. */
  readonly rules: string;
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
        <ApproverSwitch approver={approver} />
        {by !== null && <Rules by={by} approver={approver} rules={rules} />}
      </div>
    </section>
  );
}

/** Which harness answers and by whose rules, on or off, and a Try of them. */
function Rules({
  by,
  approver: { harness, problem },
  rules,
}: {
  readonly by: keyof typeof BY;
  readonly approver: ApproverState;
  readonly rules: string;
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
          Each request is a call to {harness === "codex" ? "Codex" : "Claude"} on your account. Try
          asks about a sample one.
          {harness === "codex" && " Codex also reads the AGENTS.md in its home folder."}
        </p>
      )}
      {problem === null && (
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
