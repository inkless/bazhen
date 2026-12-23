import { Lamp } from "@bazhen/web-ui/Lamp.tsx";
import { Meter } from "@bazhen/web-ui/Meter.tsx";
import { LAMP_TONES } from "@bazhen/web-ui/tone.ts";
import { memo, useId } from "react";
import { RAIL_STOP } from "../../shell/rail-stop.ts";
import { type FleetLine, contextTone, ended, lampOf, roleMark, roleOf } from "./line.ts";

export type AgentLineProps = {
  line: FleetLine;
  /** The title of the task it works on, when it has one to show. */
  taskTitle?: string | undefined;
  /** Its project, where the list holds more than one's. */
  project?: string | undefined;
  /** How long since it last said something new, as `since` writes it. */
  delta: string;
  /** The agent open in the centre. */
  current?: boolean;
  /** Whether Tab stops on it: one line of a list does, and the arrows reach the rest. */
  tabStop?: boolean;
  /** Opens the agent. One function for every line and draw, as a new one draws the line again. */
  onOpen?: (id: string) => void;
};

/**
 * One agent in the fleet, at a glance: its lamp, what it works on, how long since it last said
 * something new, its headline, and how full its context is. Its button's label is the title it
 * shows, then the agent, its project and its state in words, so what a speech user reads off the
 * line names it; the button stretches over the whole line, and the headline and context are its
 * description. The context in words is hidden, as the meter is named on its own; a description
 * still reads it.
 */
export const AgentLine = memo(function AgentLine({
  line,
  taskTitle: task,
  project,
  delta,
  current = false,
  tabStop = true,
  onOpen,
}: AgentLineProps) {
  const id = useId();
  const { lamp, word } = lampOf(line);
  const role = roleMark(roleOf(line));
  const context = line.contextUsedPercent;
  const sub = [task === undefined ? null : line.label, project ?? null, role].filter(
    (part) => part !== null,
  );
  const said = [task === undefined ? null : line.label, project ?? null, word].filter(
    (part) => part !== null,
  );
  const described = [
    line.headline === null ? null : `${id}-headline`,
    context === null ? null : `${id}-context`,
  ].filter((part) => part !== null);

  return (
    <div
      className="agent-line"
      data-agent={line.id}
      data-ended={ended(line.state) || undefined}
      data-current={current || undefined}
    >
      <span className="agent-line-head">
        <Lamp state={lamp} />
        <button
          type="button"
          className="agent-line-open"
          tabIndex={tabStop ? 0 : -1}
          {...(tabStop ? RAIL_STOP : {})}
          aria-current={current ? "page" : undefined}
          aria-label={[task ?? line.label, ...said].join(", ")}
          aria-describedby={described.length === 0 ? undefined : described.join(" ")}
          onClick={() => onOpen?.(line.id)}
        >
          <span className="agent-line-title">{task ?? line.label}</span>
        </button>
        <span className="agent-line-delta">{delta}</span>
      </span>
      {line.headline !== null && (
        <span className="agent-line-headline" id={`${id}-headline`}>
          {line.headline.text}
        </span>
      )}
      <span className="agent-line-foot">
        <span className="agent-line-word" data-tone={LAMP_TONES[lamp]}>
          {word}
        </span>
        {sub.length > 0 && <span className="agent-line-sub">{sub.join(" · ")}</span>}
        {context !== null && (
          <span className="agent-line-context">
            <span hidden id={`${id}-context`}>
              {`Context ${Math.round(context)}% used`}
            </span>
            <Meter value={context} tone={contextTone(context)} label="Context used" />
          </span>
        )}
      </span>
    </div>
  );
});
