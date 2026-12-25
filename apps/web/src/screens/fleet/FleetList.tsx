import { Button } from "@bazhen/web-ui/Button.tsx";
import { ErrorState } from "@bazhen/web-ui/ErrorState.tsx";
import { Skeleton } from "@bazhen/web-ui/Skeleton.tsx";
import { type ReactNode, useId, useLayoutEffect, useRef, useState } from "react";
import { projectName } from "../../shell/project.tsx";
import { RailHead, useStartFirst } from "../../shell/RailLists.tsx";
import { type RoleBook, definitionOf } from "../../subjects/roles.ts";
import { RenameAgentForm } from "../agent/RenameAgent.tsx";
import { AgentLine } from "./AgentLine.tsx";
import { useHeldOrder } from "./hold.ts";
import { type FleetRow, changedAt, since } from "./line.ts";
import { useLineKeys } from "./line-keys.ts";
import "./fleet.css";

/** Every project's ended agents, the newest first, as far as they are asked for. */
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
  roles: RoleBook;
  /** The clock their ages are counted to. */
  now: number;
  /** The id of the agent open in the centre, if one is. */
  current: string | undefined;
  /** One function across draws, as a new one draws every line again. */
  onOpen: (id: string) => void;
};

export type FleetListProps = LineProps & {
  /** The project they are of; undefined when none is known. */
  project: string | undefined;
  agents: readonly FleetRow[];
  /** How many of all projects' live agents were read, of how many; null when that can't be read. */
  read: number;
  liveCount: number | null;
  ended: EndedAgents;
  /** Gives why the name is refused, or null once `agent` is renamed. */
  onRename: (agent: FleetRow, name: string) => Promise<string | null>;
};

/** The rail's agents: one project's live ones, then every project's ended ones on request. */
export function FleetList({
  project,
  agents,
  read,
  liveCount,
  ended,
  onRename,
  ...lineProps
}: FleetListProps) {
  const id = useId();
  const complete = read === liveCount;
  /** Whether the keyboard is in the list: a press leaves focus on a line too, but doesn't use it. */
  const [isKeyed, setKeyed] = useState(false);
  const shown = useHeldOrder({ agents, complete, ended: ended.lines }, isKeyed);
  const listed = [...shown.live, ...shown.ended];
  const keys = useLineKeys(listed, lineProps.current);
  const startFirst = useStartFirst();
  const more = liveCount === null || read < liveCount;
  const isEmpty = complete && shown.live.length === 0;

  /** Whether the keyboard pressed Re-sort, until focus is on a line of the order it draws. */
  const resorted = useRef<boolean | null>(null);
  useLayoutEffect(() => {
    const list = keys.list.current;
    const isInside = () => list?.contains(document.activeElement) === true;
    // React tells of no blur as a focused line or button is taken away.
    const isLost = isKeyed && !isInside();
    if (resorted.current === null && !isLost) return;
    const byKeyboard = resorted.current ?? true;
    resorted.current = null;
    keys.focusStop();
    if (byKeyboard && !isInside()) list?.focus({ preventScroll: true });
    setKeyed(byKeyboard && isInside() && document.activeElement !== list);
  }, [keys, isKeyed]);

  const lines = (list: readonly FleetRow[], labelledBy: string, named = false) => (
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
              role={definitionOf(line, lineProps.roles)}
              project={named ? projectName(line.project) : undefined}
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
      tabIndex={-1}
      onFocus={(event) => {
        keys.onFocus(event);
        // Focus on the list itself is on no line to hold in place.
        setKeyed(event.target !== event.currentTarget && event.target.matches(":focus-visible"));
      }}
      onBlur={(event) => {
        if (!event.currentTarget.contains(event.relatedTarget)) setKeyed(false);
      }}
      onKeyDown={keys.onKeyDown}
    >
      <header className="fleet-list-head">
        {/* What waits takes the head's place, as a row of its own would move the lines. */}
        <h2 id={id} className={shown.updates > 0 ? "visually-hidden" : undefined}>
          {project ?? "Agents"}
        </h2>
        {shown.updates > 0 ? (
          <Button
            size="sm"
            variant="primary"
            onPress={({ pointerType }) => {
              resorted.current = pointerType === "keyboard" || pointerType === "virtual";
              shown.resort();
            }}
          >
            {`${shown.updates} ${shown.updates === 1 ? "update" : "updates"} held while you look · Re-sort`}
          </Button>
        ) : (
          <span className="fleet-list-count">{countOf(agents.length, more)}</span>
        )}
        <RailHead isEmpty={isEmpty && project !== undefined} />
      </header>
      {shown.live.length > 0 && lines(shown.live, id)}
      {isEmpty &&
        (project === undefined ? (
          <p className="fleet-list-note">No agents are running.</p>
        ) : (
          <div className="fleet-list-empty">
            <p className="fleet-list-note">No agents yet.</p>
            {startFirst}
          </div>
        ))}
      {more && (
        <p className="fleet-list-note">
          {liveCount === null
            ? "More agents may be live: how many are can't be read."
            : `More may be live here: ${read} of all projects' ${liveCount} live agents were read.`}
        </p>
      )}
      {(ended.count !== 0 || ended.asked > 0) && (
        <Ended {...ended} shown={shown.ended.length}>
          {(labelledBy) => shown.ended.length > 0 && lines(shown.ended, labelledBy, true)}
        </Ended>
      )}
    </section>
  );
}

/** How many agents the head counts: those shown, when others may be live. */
const countOf = (n: number, more: boolean) =>
  more ? `${n} shown` : `${n} ${n === 1 ? "agent" : "agents"}`;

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
        <h3 id={id}>
          {count === null ? "Ended in all projects" : `${count} ended in all projects`}
        </h3>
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
