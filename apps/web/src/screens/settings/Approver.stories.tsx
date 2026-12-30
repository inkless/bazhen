import { ShownOnce, type StoryMeta } from "@bazhen/web-ui/story-kit.tsx";
import { FakeApp } from "../app.fixture.tsx";
import { Approver as Part } from "./Approver.tsx";

export default { title: "Approver", component: Part } satisfies StoryMeta;

interface ApproverProps {
  readonly on: boolean;
  /** Whose rules it answers by. */
  readonly by?: "bazhen_rules" | "user_rules";
  /** The harness that answers. */
  readonly harness?: "claude-code" | "codex";
  /** Why the person's own rules can't be used. */
  readonly problem?: string;
}

/** The approver's part at the width Settings gives it. */
function Served({ on, by = "bazhen_rules", harness, problem }: ApproverProps) {
  const needs = {
    fields: {
      closedCount: 0,
      openCount: 0,
      openings: [],
      unansweredAt: [],
      approverOn: on,
      approverBy: by,
      approverFile: "~/.config/bazhen/prompts/approver.md",
      ...(harness === undefined ? {} : { approverHarness: harness }),
      ...(problem === undefined ? {} : { approverProblem: problem }),
    },
    lists: { open: [], closed: [] },
  };
  return (
    <FakeApp serve={() => ({ body: needs })}>
      <ShownOnce selector="[role=switch]">
        <div className="settings-body">
          <Part />
        </div>
      </ShownOnce>
    </FakeApp>
  );
}

export const Off = () => <Served on={false} />;

export const On = () => <Served on />;

/** On, by the person's rules. */
export const ByYourRules = () => <Served on by="user_rules" />;

/** On, with Codex as the approver. */
export const Codex = () => <Served on harness="codex" />;

/** On, but the person's rules can't be used. */
export const RulesUnusable = () => (
  <Served on by="user_rules" problem="prompts/approver.md can't be used: it is empty" />
);
