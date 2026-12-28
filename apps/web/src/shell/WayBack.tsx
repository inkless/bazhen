import { Icon } from "@bazhen/web-ui/Icon.tsx";
import type { ReactNode } from "react";
import "./links.css";
import { RouteLink } from "./router.tsx";
import type { Route } from "./routes.ts";

/** The way from a page back to the one it was opened from, or up to what it is part of, first in its head. */
export const WayBack = ({ to, children }: { to: Route; children: ReactNode }) => (
  <RouteLink to={to} going="back" className="bz-way-back">
    <Way>{children}</Way>
  </RouteLink>
);

/** The way back to what isn't a page of its own, and so has no address to lead to. */
export const WayBackButton = ({ onPress, children }: { onPress: () => void; children: string }) => (
  <button type="button" className="bz-way-back" onClick={onPress}>
    <Way>{children}</Way>
  </button>
);

const Way = ({ children }: { children: ReactNode }) => (
  <>
    <Icon name="chevron-left" size="md" />
    <span>{children}</span>
  </>
);
