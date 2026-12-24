import type { Grant } from "@bazhen/protocol/web";
import { use, useState } from "react";
import { StartAgentContext } from "../../shell/start-agent.ts";
import { roleOf, useRoleBook } from "../../subjects/roles.ts";
import type { TaskAgent } from "./sections.ts";

/** The role an agent started in none, or in one there is no more, is given a task in. */
const USUAL_ROLE = "worker";

/** The choice that starts an agent, which is no agent's id. */
const NEW_AGENT = "new";

/**
 * The agent picked for a task, `first` until another is. One that is no longer offered is no longer
 * picked, so a form never sends to one it doesn't show; nor is another picked in its place.
 */
export function useSendTo(agents: readonly TaskAgent[] | undefined, first = "") {
  const [picked, pick] = useState(first);
  const book = useRoleBook();
  const roleFor = (agent: TaskAgent) => {
    const role = roleOf(agent);
    // With no role read, the agent's own is the best guess.
    return role !== null && (book.size === 0 || book.has(role)) ? role : USUAL_ROLE;
  };
  const offered = (agents ?? []).toSorted((a, b) => a.name.localeCompare(b.name));
  const to = offered.find(({ id }) => id === picked);
  return {
    offered,
    pick,
    /** Whom the task goes to, in the role that agent was started in; null with no one picked. */
    grant: to === undefined ? null : { agentId: to.id, role: roleFor(to) },
  };
}

export type SendToProps = {
  offered: readonly TaskAgent[];
  pick: (id: string) => void;
  grant: Grant | null;
  isDisabled: boolean;
  /** The id of the words that say why the form was refused, once it was. */
  refusal: string | undefined;
};

/** Picks an agent. A native select, for a phone's own picker and a fleet of any size. */
export function SendTo({ offered, pick, grant, isDisabled, refusal }: SendToProps) {
  const start = use(StartAgentContext);
  return (
    <label className="task-field">
      <span>Send to</span>
      <select
        value={grant?.agentId ?? ""}
        disabled={isDisabled}
        aria-describedby={refusal}
        onChange={({ target }) => (target.value === NEW_AGENT ? start?.() : pick(target.value))}
      >
        <option value="">Choose an agent</option>
        {offered.map(({ id, name }) => (
          <option key={id} value={id}>
            {name}
          </option>
        ))}
        {start !== null && <option value={NEW_AGENT}>A new agent</option>}
      </select>
    </label>
  );
}

/** What is wrong in a form, read out as it is said. */
export const Problem = ({ id, why }: { id: string; why: string | null }) =>
  why !== null && (
    <p id={id} className="task-problem" role="alert">
      {why}
    </p>
  );
