import { AgentColor, AgentIcon, type RoleDefinition } from "@bazhen/protocol/web";
import { Icon, type IconProps } from "@bazhen/web-ui/Icon.tsx";
import "./role-icon.css";

/** The drawing of each icon a role file can name. */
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
 * The icon a role's file gives it, in the color it gives, or else the text's; nothing for a role
 * with none. A name that only another version of the daemon knows counts as none. It is hidden from
 * a screen reader, as the role's name is always beside it.
 */
export function RoleIcon({ role }: { role: Pick<RoleDefinition, "icon" | "color"> }) {
  const icon = AgentIcon.safeParse(role.icon).data;
  if (icon === undefined) return null;
  return (
    <span className="role-icon" data-color={AgentColor.safeParse(role.color).data}>
      <Icon name={DRAWN[icon]} size="sm" />
    </span>
  );
}
