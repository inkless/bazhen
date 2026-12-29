import type { PresetDefinition } from "@bazhen/protocol/web";
import { IconButton } from "@bazhen/web-ui/Button.tsx";
import { Icon } from "@bazhen/web-ui/Icon.tsx";
import { Lamp } from "@bazhen/web-ui/Lamp.tsx";
import { Meter } from "@bazhen/web-ui/Meter.tsx";
import { LAMP_TONES } from "@bazhen/web-ui/tone.ts";
import { Tooltip } from "@bazhen/web-ui/Tooltip.tsx";
import { memo, useId } from "react";
import { saidAgent } from "../../subjects/agent-name.tsx";
import { RemoteTag } from "../../subjects/RemoteTag.tsx";
import { type FleetLine, contextTone, ended, lampOf, presetNameOf } from "./line.ts";
import { PresetIcon } from "./PresetIcon.tsx";

export type AgentLineProps = {
  line: FleetLine;
  /** The preset it was started from, if the daemon still has it. */
  preset?: PresetDefinition | undefined;
  /** How long since it last said something new, as `since` writes it. */
  delta: string;
  /** What it has in the background, to follow its word, as `leftRunning` says it. */
  left?: string;
  /** What its project is called, where no heading over the line says it. */
  project?: string | undefined;
  /** The agent open in the centre. */
  current?: boolean;
  /** Whether Tab stops on it: one line of a list does, and the arrows reach the rest. */
  tabStop?: boolean;
  /** Opens the agent. One function for every line and draw, as a new one draws the line again. */
  onOpen?: (id: string) => void;
  /** Unpins the agent, by a mouse on its pin; without it the pin is a picture. One function, as `onOpen`. */
  onUnpin?: ((line: FleetLine) => void) | undefined;
};

/**
 * One agent in the fleet, at a glance: its lamp, its preset's icon if that has one, its name, its
 * preset, its project if it is given, that it works on another computer, how long since it last said
 * something new, its headline, its state with what it left running, the model it runs on, and how
 * full its context is.
 * Its button's label is the name it shows, then that state in words, so what a speech user reads off
 * the line names it; the button stretches over the whole line, and the preset, the project, the
 * headline, the model and the context are its description. The context in words is hidden, as the meter is named on its
 * own; a description still reads it.
 * The pin is a button for a mouse alone: a finger that just misses the line would unpin its agent.
 */
export const AgentLine = memo(function AgentLine({
  line,
  preset,
  delta,
  left = "",
  project,
  current = false,
  tabStop = true,
  onOpen,
  onUnpin,
}: AgentLineProps) {
  const id = useId();
  const { lamp, word } = lampOf(line);
  const presetName = presetNameOf(line, preset);
  const context = line.contextUsedPercent;
  const described = [
    line.pinned ? `${id}-pinned` : null,
    presetName === null ? null : `${id}-preset`,
    line.remote ? `${id}-remote` : null,
    project === undefined ? null : `${id}-project`,
    line.headline === null ? null : `${id}-headline`,
    line.model === null ? null : `${id}-model`,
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
        {preset !== undefined && <PresetIcon preset={preset} />}
        <span className="agent-line-who">
          <button
            type="button"
            className="agent-line-open"
            tabIndex={tabStop ? 0 : -1}
            aria-current={current ? "page" : undefined}
            aria-label={`${saidAgent(line.label)}, ${word}${left}`}
            aria-describedby={described.length === 0 ? undefined : described.join(" ")}
            onClick={() => onOpen?.(line.id)}
          >
            <span className="agent-line-title">{line.label}</span>
          </button>
          {presetName !== null && (
            <span className="agent-line-preset">
              <span>
                <span id={`${id}-preset`}>{presetName}</span>
              </span>
            </span>
          )}
          {project !== undefined && (
            <span className="agent-line-project">
              <span>
                <span id={`${id}-project`}>{project}</span>
              </span>
            </span>
          )}
          {line.remote && <RemoteTag id={`${id}-remote`} />}
        </span>
        {line.pinned && (
          <span className="agent-line-pin" id={`${id}-pinned`}>
            <Icon name="pin" size="sm" label="Pinned" />
          </span>
        )}
        {line.pinned && onUnpin !== undefined && (
          <span className="agent-line-unpin">
            <Tooltip text={`Unpin ${line.label}`}>
              <IconButton
                size="sm"
                icon="pin"
                aria-label={`Unpin ${line.label}`}
                excludeFromTabOrder
                preventFocusOnPress
                onPress={({ pointerType }) => {
                  if (pointerType === "touch") onOpen?.(line.id);
                  else onUnpin(line);
                }}
              />
            </Tooltip>
          </span>
        )}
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
          {left !== "" && <span className="agent-line-left">{left}</span>}
        </span>
        {(line.model !== null || context !== null) && (
          <span className="agent-line-figures">
            {line.model !== null && (
              <span className="agent-line-model" id={`${id}-model`}>
                {line.model}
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
        )}
      </span>
    </div>
  );
});
