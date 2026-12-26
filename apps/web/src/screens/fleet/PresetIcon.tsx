import { AgentColor, AgentIcon, type PresetDefinition } from "@bazhen/protocol/web";
import { Icon, type IconProps } from "@bazhen/web-ui/Icon.tsx";
import "./preset-icon.css";

/** The drawing of each icon a preset file can name. */
const DRAWN: Readonly<Record<AgentIcon, IconProps["name"]>> = {
  flag: "flag",
  hammer: "hammer",
  eye: "eye",
  compass: "compass",
  flask: "flask-conical",
  bug: "bug",
  book: "book-open",
  pen: "pen-line",
  shield: "shield",
  star: "star",
};

/**
 * The icon a preset's file gives it, in the color it gives, or else the text's; nothing for a preset
 * with none. A name that only another version of the daemon knows counts as none. It is hidden from
 * a screen reader, as the preset's name is always beside it.
 */
export function PresetIcon({ preset }: { preset: Pick<PresetDefinition, "icon" | "color"> }) {
  const icon = AgentIcon.safeParse(preset.icon).data;
  if (icon === undefined) return null;
  return (
    <span className="preset-icon" data-color={AgentColor.safeParse(preset.color).data}>
      <Icon name={DRAWN[icon]} size="sm" />
    </span>
  );
}
