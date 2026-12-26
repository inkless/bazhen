import { Button } from "@bazhen/web-ui/Button.tsx";
import { EmptyState } from "@bazhen/web-ui/EmptyState.tsx";
import { type ReactNode, useEffect, useRef } from "react";
import { NoDetails, useShowFleet } from "./frame.ts";
import "./links.css";
import "./page-message.css";
import { RouteLink, type RouteLinkProps } from "./router.tsx";

type PageMessageProps = {
  /** Why the region has nothing else in it, as a sentence. */
  title: string;
  /** The ways on from here: buttons, and `PageLink`s. */
  children?: ReactNode;
};

/** The first way on from the message in `region`, if it has one. */
export const firstWayIn = (region: Element) =>
  region.querySelector<HTMLElement>(".page-message-ways :is(button, a)");

/**
 * What a whole page says in place of its content, in the middle of it, with no Details beside it.
 * Focus on the region around it moves to its first way on, so no ring is drawn round a whole page.
 */
export function PageMessage({ title, children }: PageMessageProps) {
  const message = useRef<HTMLDivElement>(null);
  useEffect(() => {
    const { activeElement, body } = document;
    if (message.current === null || activeElement === body) return;
    if (activeElement?.contains(message.current)) firstWayIn(message.current)?.focus();
  }, []);
  return (
    <div ref={message} className="page-message">
      <NoDetails />
      <EmptyState title={title}>
        {children !== undefined && <div className="page-message-ways">{children}</div>}
      </EmptyState>
    </div>
  );
}

/** A way on from a `PageMessage`, drawn as the buttons beside it. */
export const PageLink = ({ to, children }: Pick<RouteLinkProps, "to" | "children">) => (
  <RouteLink to={to} className="bz-shell-back-link">
    {children}
  </RouteLink>
);

/** The way on to the agents and shells, in a window that doesn't list them beside the page. */
export function FleetWay() {
  const show = useShowFleet();
  return show !== null && <Button onPress={show}>Go to Fleet</Button>;
}

/** The one way on from an address of no agent or shell. */
export const WayOut = () =>
  useShowFleet() === null ? (
    <PageLink to={{ name: "needs-you" }}>Go to Needs you</PageLink>
  ) : (
    <FleetWay />
  );
