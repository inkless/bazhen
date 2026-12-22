import { type ReactNode, useId, useMemo } from "react";
import type { AgentListGroup } from "../../subjects/fleet.ts";
import { AgentLine } from "./AgentLine.tsx";
import { type FleetLine, changedAt, since } from "./line.ts";
import "./fleet.css";

export type AgentLinesProps = {
  lines: readonly FleetLine[];
  /** The title of the task each agent works on, by its id. */
  titles: ReadonlyMap<string, string>;
  /** The clock their ages are counted to. */
  now: number;
  /** The id of the agent open in the centre, if one is. */
  current: string | undefined;
  /** One function across draws, as a new one draws every line again. */
  onOpen: (id: string) => void;
  /** The id of the heading that names the list. */
  labelledBy: string;
};

/** A list of agents, in the order given. */
export function AgentLines({ lines, titles, now, current, onOpen, labelledBy }: AgentLinesProps) {
  return (
    <ul aria-labelledby={labelledBy}>
      {lines.map((line) => (
        <li key={line.id}>
          <AgentLine
            line={line}
            taskTitle={titles.get(line.id)}
            delta={since(changedAt(line), now)}
            current={line.id === current}
            onOpen={onOpen}
          />
        </li>
      ))}
    </ul>
  );
}

export type FleetListProps = Omit<AgentLinesProps, "lines" | "labelledBy"> & {
  groups: readonly Pick<AgentListGroup, "id" | "project" | "agentIds">[];
  agents: readonly FleetLine[];
  /** How many agents are live in all, shown or not; null when that can't be read. */
  liveCount: number | null;
  /** What follows the live agents: the ended ones. */
  children?: ReactNode;
};

/** The rail's agents, under the project each is of. */
export function FleetList({ groups, agents, liveCount, children, ...lines }: FleetListProps) {
  const id = useId();
  const projects = useMemo(() => {
    const byId = new Map(agents.map((agent) => [agent.id, agent]));
    return groups
      .map((group) => ({ ...group, lines: group.agentIds.flatMap((one) => byId.get(one) ?? []) }))
      .filter((group) => group.lines.length > 0);
  }, [groups, agents]);
  const count = projects.reduce((sum, project) => sum + project.lines.length, 0);
  const more = liveCount === null || count < liveCount;
  return (
    <section className="fleet-list" aria-labelledby={id}>
      <header className="fleet-list-head">
        <h2 id={id}>Agents</h2>
        <span className="fleet-list-count">{`${count}${more ? " shown" : " live"}`}</span>
      </header>
      {projects.map((project) => (
        <section key={project.id} aria-labelledby={`${id}-${project.id}`}>
          <h3 id={`${id}-${project.id}`} className="fleet-list-project">
            {project.project}
          </h3>
          <AgentLines {...lines} lines={project.lines} labelledBy={`${id}-${project.id}`} />
        </section>
      ))}
      {liveCount === 0 && count === 0 && <p className="fleet-list-note">No agents are running.</p>}
      {more && (
        <p className="fleet-list-note">
          {liveCount === null
            ? "More agents may be live: how many are can't be read."
            : `${count} of ${liveCount} live agents are shown.`}
        </p>
      )}
      {children}
    </section>
  );
}
