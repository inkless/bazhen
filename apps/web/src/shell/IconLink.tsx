import "./links.css";
import { Icon } from "@bazhen/web-ui/Icon.tsx";
import type { IconName } from "@bazhen/web-ui/icons.generated.tsx";
import { usePrograms, waits } from "../subjects/programs.ts";
import { RouteLink } from "./router.tsx";
import type { Route } from "./routes.ts";

interface IconLinkProps {
  readonly to: Route;
  readonly name: string;
  readonly icon: IconName;
  /** What waits there: a dot on the icon, and words after the name to a reader. */
  readonly waiting?: string | undefined;
}

/** A way to `to`, its icon alone on screen and its name to a reader. */
export const IconLink = ({ to, name, icon, waiting }: IconLinkProps) => (
  <RouteLink to={to} className="bz-shell-icon-link">
    <span className="visually-hidden">{waiting === undefined ? name : `${name}, ${waiting}`}</span>
    <Icon name={icon} />
    {waiting !== undefined && <span className="bz-shell-icon-dot" data-tone="attention" />}
  </RouteLink>
);

/** The way to Settings, marked while a program waits there to be confirmed. */
export function SettingsLink() {
  const programs = usePrograms();
  const known = programs.status === "loading" ? undefined : programs.data?.programs;
  return (
    <IconLink
      to={{ name: "settings" }}
      name="Settings"
      icon="settings"
      waiting={known?.some(waits) === true ? "a program waits to be confirmed" : undefined}
    />
  );
}
