import type { RoleDefinition } from "@bazhen/protocol/web";
import { Lamp } from "@bazhen/web-ui/Lamp.tsx";
import { Meter } from "@bazhen/web-ui/Meter.tsx";
import { LAMP_TONES } from "@bazhen/web-ui/tone.ts";
import { memo, useId } from "react";
import { type FleetLine, contextTone, ended, lampOf, roleNameOf } from "./line.ts";
import { RoleIcon } from "./RoleIcon.tsx";

export type AgentLineProps = {
  line: FleetLine;
  /** The title of the task it works on, when it has one to show. */
  taskTitle?: string | undefined;
  /** The role it was started in, if the daemon still has it. */
  role?: RoleDefinition | undefined;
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
 * One agent in the fleet, at a glance: its lamp, its role's icon if that has one, what it works on,
 * how long since it last said something new, its headline, its role, and how full its context is.
 * Its button's label is the title it shows, then the agent, its project and its state in words, so
 * what a speech user reads off the line names it; the button stretches over the whole line, and the
 * role, the headline and the context are its description. The context in words is hidden, as the
 * meter is named on its own; a description still reads it.
 */
export const AgentLine = memo(function AgentLine({
  line,
  taskTitle: task,
  role,
  project,
  delta,
  current = false,
  tabStop = true,
  onOpen,
}: AgentLineProps) {
  const id = useId();
  const { lamp, word } = lampOf(line);
  const roleName = roleNameOf(line, role);
  const context = line.contextUsedPercent;
  const place = [task === undefined ? null : line.label, project ?? null].filter(
    (part) => part !== null,
  );
  const described = [
    roleName === null ? null : `${id}-role`,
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
        {role !== undefined && <RoleIcon role={role} />}
        <button
          type="button"
          className="agent-line-open"
          tabIndex={tabStop ? 0 : -1}
          aria-current={current ? "page" : undefined}
          aria-label={[task ?? line.label, ...place, word].join(", ")}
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
        {(place.length > 0 || roleName !== null) && (
          <span className="agent-line-sub">
            {place.join(" · ")}
            {place.length > 0 && roleName !== null && " · "}
            {roleName !== null && <span id={`${id}-role`}>{roleName}</span>}
          </span>
        )}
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
