import { Button } from "@bazhen/web-ui/Button.tsx";
import { ErrorState } from "@bazhen/web-ui/ErrorState.tsx";
import { Skeleton } from "@bazhen/web-ui/Skeleton.tsx";
import { type ReactNode, useId, useLayoutEffect, useRef } from "react";
import { useRailHead } from "../../shell/RailLists.tsx";
import type { AgentListGroup } from "../../subjects/fleet.ts";
import { RenameAgentForm } from "../agent/RenameAgent.tsx";
import { AgentLine } from "./AgentLine.tsx";
import { useHeldOrder } from "./hold.ts";
import { type FleetRow, changedAt, since } from "./line.ts";
import { useLineKeys } from "./line-keys.ts";
import "./fleet.css";

/** The ended agents, the newest first, as far as they are asked for. */
export type EndedAgents = {
  /** How many have ended in all; null when that can't be read. */
  count: number | null;
  /** How many are asked for: none until the person asks. */
  asked: number;
  lines: readonly FleetRow[];
  loading: boolean;
  /** Why they can't be read, when they can't. */
  problem: string | null;
  onToggle: () => void;
  /** Left out when no more can be shown. */
  onShowMore?: (() => void) | undefined;
};

type LineProps = {
  /** The title of the task each agent works on, by its id. */
  titles: ReadonlyMap<string, string>;
  /** The clock their ages are counted to. */
  now: number;
  /** The id of the agent open in the centre, if one is. */
  current: string | undefined;
  /** One function across draws, as a new one draws every line again. */
  onOpen: (id: string) => void;
};

export type FleetListProps = LineProps & {
  groups: readonly Pick<AgentListGroup, "id" | "project" | "agentIds">[];
  agents: readonly FleetRow[];
  /** How many agents are live in all, shown or not; null when that can't be read. */
  liveCount: number | null;
  ended: EndedAgents;
  /** Gives why the name is refused, or null once `agent` is renamed. */
  onRename: (agent: FleetRow, name: string) => Promise<string | null>;
};

/** The rail's agents: the live under the project each is of, then the ended on request. */
export function FleetList({
  groups,
  agents,
  liveCount,
  ended,
  onRename,
  ...lineProps
}: FleetListProps) {
  const id = useId();
  const complete = agents.length === liveCount;
  const shown = useHeldOrder({ groups, agents, complete, ended: ended.lines });
  const listed = [...shown.projects.flatMap(({ lines }) => lines), ...shown.ended];
  const keys = useLineKeys(listed, lineProps.current);
  const head = useRailHead();
  const more = liveCount === null || agents.length < liveCount;

  const lines = (list: readonly FleetRow[], labelledBy: string) => (
    <ul aria-labelledby={labelledBy}>
      {list.map((line) => (
        <li key={line.id}>
          {keys.renaming === line.id ? (
            <div className="fleet-list-rename">
              <RenameAgentForm
                name={line.name ?? ""}
                harness={line.harness}
                onRename={(name) => onRename(line, name)}
                onDone={keys.onRenamed}
              />
            </div>
          ) : (
            <AgentLine
              line={line}
              taskTitle={lineProps.titles.get(line.id)}
              delta={since(changedAt(line), lineProps.now)}
              current={line.id === lineProps.current}
              tabStop={line.id === keys.stop}
              onOpen={lineProps.onOpen}
            />
          )}
        </li>
      ))}
    </ul>
  );

  return (
    <section
      ref={keys.list}
      className="fleet-list"
      aria-labelledby={id}
      onFocus={keys.onFocus}
      onKeyDown={keys.onKeyDown}
    >
      <header className="fleet-list-head">
        {/* What waits takes the head's place, as a row of its own would move the lines. */}
        <h2 id={id} className={shown.updates > 0 ? "visually-hidden" : undefined}>
          Agents
        </h2>
        {shown.updates > 0 ? (
          <Button
            size="sm"
            variant="primary"
            onPress={() => {
              // The button goes, so focus moves to a line first.
              keys.focusStop();
              shown.resort();
            }}
          >
            {`${shown.updates} ${shown.updates === 1 ? "update" : "updates"} held while you look · Re-sort`}
          </Button>
        ) : (
          <span className="fleet-list-count">{`${agents.length}${more ? " shown" : " live"}`}</span>
        )}
        {head}
      </header>
      {shown.projects.map((project) => (
        <section key={project.id} aria-labelledby={`${id}-${project.id}`}>
          <h3 id={`${id}-${project.id}`} className="fleet-list-project">
            {project.project}
          </h3>
          {lines(project.lines, `${id}-${project.id}`)}
        </section>
      ))}
      {liveCount === 0 && shown.projects.length === 0 && (
        <p className="fleet-list-note">No agents are running.</p>
      )}
      {more && (
        <p className="fleet-list-note">
          {liveCount === null
            ? "More agents may be live: how many are can't be read."
            : `${agents.length} of ${liveCount} live agents are shown.`}
        </p>
      )}
      {(ended.count !== 0 || ended.asked > 0) && (
        <Ended {...ended} shown={shown.ended.length}>
          {(labelledBy) => shown.ended.length > 0 && lines(shown.ended, labelledBy)}
        </Ended>
      )}
    </section>
  );
}

type EndedProps = Omit<EndedAgents, "lines"> & {
  /** How many lines `children` draws. */
  shown: number;
  /** Draws the lines, labelled by the element of the id given. */
  children: (labelledBy: string) => ReactNode;
};

/** How many agents have ended, and the newest of them on request. */
function Ended({ count, asked, shown, loading, problem, children, ...actions }: EndedProps) {
  const id = useId();
  const box = useRef<HTMLElement>(null);
  const { onToggle, onShowMore } = actions;
  const more = onShowMore !== undefined;
  const pressedAt = useRef<number | null>(null);
  useLayoutEffect(() => {
    if (loading || pressedAt.current === null) return;
    const first = Math.min(pressedAt.current, shown - 1);
    pressedAt.current = null;
    if (more || document.activeElement !== document.body) return;
    box.current?.querySelectorAll<HTMLElement>(".agent-line-open")[first]?.focus();
  }, [loading, more, shown]);
  return (
    <section ref={box} aria-labelledby={id}>
      <div className="fleet-list-ended">
        <h3 id={id}>{count === null ? "Ended" : `${count} ended`}</h3>
        <Button size="sm" variant="quiet" aria-expanded={asked > 0} onPress={onToggle}>
          {asked === 0 ? "Show ended" : "Hide ended"}
        </Button>
      </div>
      {problem !== null && <ErrorState message={problem} />}
      {loading && shown === 0 && <Skeleton label="Loading the ended agents" />}
      {children(id)}
      {onShowMore !== undefined && (
        <div className="fleet-list-ended">
          <Button
            size="sm"
            isPending={loading}
            onPress={() => {
              pressedAt.current = shown;
              onShowMore();
            }}
          >
            Show more
          </Button>
        </div>
      )}
    </section>
  );
}
