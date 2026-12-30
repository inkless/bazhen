import "./links.css";
import { Icon } from "@bazhen/web-ui/Icon.tsx";
import type { IconName } from "@bazhen/web-ui/icons.generated.tsx";
import { pluginWaits, usePlugins } from "../subjects/plugins.ts";
import { RouteLink, useRoute } from "./router.tsx";
import type { Route } from "./routes.ts";

interface IconLinkProps {
  readonly to: Route;
  readonly name: string;
  readonly icon: IconName;
  /** What waits there: a dot on the icon, and words after the name to a reader. */
  readonly waiting?: string | undefined;
  /** Whether the page is one that opens from there. */
  readonly isWithin?: boolean;
}

/** A way to `to`, its icon alone on screen and its name to a reader. */
export const IconLink = ({ to, name, icon, waiting, isWithin = false }: IconLinkProps) => (
  <RouteLink to={to} className="bz-shell-icon-link" isWithin={isWithin}>
    <span className="visually-hidden">{waiting === undefined ? name : `${name}, ${waiting}`}</span>
    <Icon name={icon} />
    {waiting !== undefined && <span className="bz-shell-icon-dot" data-tone="attention" />}
  </RouteLink>
);

/** The way to Settings, marked while a plugin waits there to be confirmed. */
export function SettingsLink() {
  const plugins = usePlugins();
  const route = useRoute();
  const isWithin =
    route?.name === "settings" || route?.name === "presets" || route?.name === "spending";
  const waits = plugins.status !== "loading" && plugins.data?.plugins.some(pluginWaits) === true;
  return (
    <IconLink
      to={{ name: "settings" }}
      name="Settings"
      icon="settings"
      isWithin={isWithin}
      waiting={waits ? "a plugin waits to be confirmed" : undefined}
    />
  );
}
