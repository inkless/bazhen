import { Icon } from "@bazhen/web-ui/Icon.tsx";
import type { ReactNode } from "react";
import "./links.css";
import { RouteLink } from "./router.tsx";
import type { Route } from "./routes.ts";

/** The way from a page back to the one it was opened from, or up to what it is part of, first in its head. */
export const WayBack = ({ to, children }: { to: Route; children: ReactNode }) => (
  <RouteLink to={to} className="bz-way-back">
    <Icon name="chevron-left" size="md" />
    <span>{children}</span>
  </RouteLink>
);
