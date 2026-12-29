import { Button } from "@bazhen/web-ui/Button.tsx";
import { type MouseEvent, useCallback, useId, useLayoutEffect, useRef, useState } from "react";
import { RailHead, useStartFirst } from "../../shell/RailLists.tsx";
import { type PresetBook, definitionOf } from "../../subjects/presets.ts";
import { RenameAgentForm } from "../agent/RenameAgent.tsx";
import { AgentLine } from "./AgentLine.tsx";
import { useHeldOrder } from "./hold.ts";
import { leftRunning } from "./background.ts";
import { type FleetRow, changedAt, lampOf, since } from "./line.ts";
import { useLineKeys } from "./line-keys.ts";
import "./fleet.css";

type LineProps = {
  presets: PresetBook;
  /** The clock their ages are counted to. */
  now: number;
  /** The id of the agent open in the centre, if one is. */
  current: string | undefined;
  /** One function across draws, as a new one draws every line again. */
  onOpen: (id: string) => void;
};

/** A project whose agents are under a heading of their own. */
export type FleetGroup = { readonly id: string; readonly name: string };

/** The agent whose pin was pressed. */
export type Unpinned = Pick<FleetRow, "id" | "label">;

export type FleetListProps = LineProps & {
  /** The project they are of, or what all of them are called. */
  project: string;
  /** The project each is under a heading of, where they are of several; one function across draws. */
  groupOf?: ((agent: FleetRow) => FleetGroup | undefined) | undefined;
  /** Where they are of several projects, each one's follow another's. */
  agents: readonly FleetRow[];
  /** How many of all projects' live agents were read, of how many; null when that can't be read. */
  read: number;
  liveCount: number | null;
  /** Gives why the name is refused, or null once `agent` is renamed. */
  onRename: (agent: FleetRow, name: string) => Promise<string | null>;
  /** One function across draws, as `onOpen`. */
  onUnpin: (agent: Unpinned) => void;
};

/** The rail's agents: the live ones of one project, or of all under a heading each. */
export function FleetList({
  project,
  groupOf,
  agents,
  read,
  liveCount,
  onRename,
  onUnpin,
  ...lineProps
}: FleetListProps) {
  const id = useId();
  const complete = read === liveCount;
  /** Whether the keyboard is in the list: a press leaves focus on a line too, but doesn't use it. */
  const [isKeyed, setKeyed] = useState(false);
  const shown = useHeldOrder({ agents, complete }, isKeyed);
  const keys = useLineKeys(shown.lines, lineProps.current);
  const startFirst = useStartFirst();
  const more = liveCount === null || read < liveCount;
  const isEmpty = complete && shown.lines.length === 0;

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

  /** Whether the last click here was on a pin: a second one in a row lands on what moved there. */
  const isUnpinned = useRef(false);
  const { unpinning } = shown;
  const unpin = useCallback(
    (agent: Unpinned) => {
      isUnpinned.current = true;
      unpinning(agent.id);
      onUnpin(agent);
    },
    [unpinning, onUnpin],
  );
  const dropSecondClick = (event: MouseEvent) => {
    if (event.detail > 1 && isUnpinned.current) {
      event.preventDefault();
      event.stopPropagation();
    } else isUnpinned.current = false;
  };

  const linesOf = (those: readonly FleetRow[], labelledBy: string) => {
    const rest = those.findIndex(({ pinned }) => !pinned);
    return (
      <ul aria-labelledby={labelledBy}>
        {those.map((line, at) => (
          <li key={line.id} className={at > 0 && at === rest ? "fleet-list-rest" : undefined}>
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
                preset={definitionOf(line, lineProps.presets)}
                delta={since(changedAt(line), lineProps.now)}
                left={leftRunning(line.background, lampOf(line).word, lineProps.now)}
                current={line.id === lineProps.current}
                tabStop={line.id === keys.stop}
                onOpen={lineProps.onOpen}
                onUnpin={unpin}
              />
            )}
          </li>
        ))}
      </ul>
    );
  };
  const drawn =
    groupOf === undefined
      ? linesOf(shown.lines, id)
      : [...Map.groupBy(shown.lines, (line) => groupOf(line)?.id ?? "")].map(([group, those]) => {
          const [first] = those;
          const headed = `${id}-${group}`;
          return (
            <div key={group} className="fleet-group">
              <div className="fleet-group-head">
                <h3 id={headed}>{first && groupOf(first)?.name}</h3>
                <span className="fleet-list-count">{those.length}</span>
              </div>
              {linesOf(those, headed)}
            </div>
          );
        });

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
      onMouseDownCapture={dropSecondClick}
      onClickCapture={dropSecondClick}
    >
      <header className="fleet-list-head">
        {/* What waits takes the head's place, as a row of its own would move the lines. */}
        <h2 id={id} className={shown.updates > 0 ? "visually-hidden" : undefined}>
          {project}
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
        <RailHead isEmpty={isEmpty} />
      </header>
      {shown.lines.length > 0 && drawn}
      {isEmpty && (
        <div className="fleet-list-empty">
          <p className="fleet-list-note">No agents yet.</p>
          {startFirst}
        </div>
      )}
      {more && (
        <p className="fleet-list-note">
          {liveCount === null
            ? "More agents may be live: how many are can't be read."
            : `More may be live here: ${read} of all projects' ${liveCount} live agents were read.`}
        </p>
      )}
    </section>
  );
}

/** How many agents the head counts: those shown, when others may be live. */
const countOf = (n: number, more: boolean) =>
  more ? `${n} shown` : `${n} ${n === 1 ? "agent" : "agents"}`;
