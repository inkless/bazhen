import type { PageQuestion } from "@bazhen/protocol/web";
import type { ReactNode } from "react";
import { AgentLabel } from "../../subjects/agent-name.tsx";

export type FatesProps = {
  /** The open questions about the page, one of an agent each. */
  asked: readonly PageQuestion[];
  /** Those of them that close. */
  closing: readonly PageQuestion[];
  /** The agent the answers go to, by its id, or null for none yet. */
  to: string | null;
  /** The label of an agent, or null for one that isn't known. */
  labelOf: (agent: string) => string | null;
};

/** What becomes of agents' questions in Needs you as the answers are sent, and which agent is told. */
export function Fates({ asked, closing, to, labelOf }: FatesProps) {
  const name = ({ agentId }: PageQuestion) => {
    const label = labelOf(agentId);
    return label === null ? "an agent" : <AgentLabel label={label} />;
  };
  const isTo = ({ agentId }: PageQuestion) => agentId === to;
  /** The questions of `all`, the first by its agent's name: that is whom the answers go to, if any. */
  const whose = (all: readonly PageQuestion[], the = "the"): ReactNode => {
    const [first, second] = [...all.filter(isTo), ...all.filter((one) => !isTo(one))];
    if (first === undefined) return null;
    if (second === undefined) return <>{name(first)}'s question</>;
    const others = all.length === 2 ? name(second) : `${all.length - 1} others`;
    return (
      <>
        {the} questions of {name(first)} and {others}
      </>
    );
  };
  const staying = asked.filter((one) => !closing.includes(one));
  const told = closing.filter((one) => !isTo(one));
  const [other] = told;
  const whom = () => {
    if (closing.length === 1) return "it";
    if (told.length === closing.length) return told.length === 2 ? "both" : "them";
    return told.length === 1 && other !== undefined ? name(other) : "the others";
  };
  return (
    <>
      {staying.length > 0 && (
        <p className="answers-said">
          {whose(staying, "The")} {staying.length === 1 ? "stays" : "stay"} in Needs you until the
          rest is answered.
        </p>
      )}
      {closing.length > 0 && (
        <p className="answers-said">
          This closes {whose(closing)} in Needs you
          {told.length > 0 && <>, and tells {whom()} that you answered</>}.
        </p>
      )}
    </>
  );
}
