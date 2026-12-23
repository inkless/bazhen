import { type ReactNode, useId, useState } from "react";
import { useRoles } from "../../subjects/launch.ts";
import { failureOf } from "../needs-you/NeedRowView.tsx";
import type { TaskAgent } from "./sections.ts";

/** The role a task is given in unless the person picks another. */
const USUAL_ROLE = "worker";

/**
 * The agent and the role picked for a task. An agent that is no longer offered is no longer
 * picked, so a form never gives a task to one it doesn't show; nor is another picked in its place.
 */
export function useAssignee(agents: readonly TaskAgent[] | undefined, isWanted: boolean) {
  const read = useRoles(isWanted);
  const [agentPicked, pickAgent] = useState("");
  const [rolePicked, pickRole] = useState(USUAL_ROLE);
  const offered = (agents ?? []).toSorted((a, b) => a.name.localeCompare(b.name));
  const roles = read.status === "ready" ? read.roles : [];
  const agentId = offered.some(({ id }) => id === agentPicked) ? agentPicked : "";
  const role = (roles.find(({ key }) => key === rolePicked) ?? roles[0])?.key ?? null;
  return {
    offered,
    roles,
    agentId,
    role,
    pickAgent,
    pickRole,
    /** Whom the task is given to, once an agent is picked and its role is known. */
    grant: agentId === "" || role === null ? null : { agentId, role },
    why: read.status === "failed" ? `Couldn't read the roles: ${failureOf(read.error)}` : null,
  };
}

export type AssigneeFieldsProps = Omit<ReturnType<typeof useAssignee>, "grant"> & {
  /** What the choice of no agent is called. */
  none: string;
  isDisabled: boolean;
  /** The id of the words that say why the form was refused, once it was. */
  refusal: string | undefined;
  /** Drawn after the fields, on their line where there is room. */
  children?: ReactNode;
};

/** Picks an agent and its role. Native selects, for a phone's own picker and a fleet of any size. */
export function AssigneeFields({
  offered,
  roles,
  agentId,
  role,
  pickAgent,
  pickRole,
  why,
  none,
  isDisabled,
  refusal,
  children,
}: AssigneeFieldsProps) {
  const id = useId();
  return (
    <>
      <div className="task-assignee">
        <label className="task-field">
          <span>Agent</span>
          <select
            value={agentId}
            disabled={isDisabled}
            aria-describedby={refusal}
            onChange={(event) => pickAgent(event.target.value)}
          >
            <option value="">{none}</option>
            {offered.map((agent) => (
              <option key={agent.id} value={agent.id}>
                {agent.name}
              </option>
            ))}
          </select>
        </label>
        <label className="task-field">
          <span>Role</span>
          <select
            value={role ?? ""}
            disabled={isDisabled || role === null}
            aria-describedby={why === null ? refusal : id}
            onChange={(event) => pickRole(event.target.value)}
          >
            {role === null && <option value="">Not read yet</option>}
            {roles.map(({ key, title }) => (
              <option key={key} value={key}>
                {title}
              </option>
            ))}
          </select>
        </label>
        {children}
      </div>
      <Problem id={id} why={why} />
    </>
  );
}

/** What is wrong in a form, read out as it is said. */
export const Problem = ({ id, why }: { id: string; why: string | null }) =>
  why !== null && (
    <p id={id} className="task-problem" role="alert">
      {why}
    </p>
  );
