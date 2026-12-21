import "@bazhen/web-ui/tokens.generated.css";
import "@bazhen/web-ui/ui.css";
import "./shell.css";
import { EmptyState } from "@bazhen/web-ui/EmptyState.tsx";
import { type ReactNode, useEffect } from "react";
import { useNeedsYou } from "../subjects/needs-you.ts";
import { navigate, RouteLink, usePath, useRoute } from "./router.tsx";
import { HOME, pathOf, type Route, type RouteName } from "./routes.ts";

/**
 * What fills the centre for each route, which the app hands the shell: it never imports a screen.
 * Each is given the route it shows, its params included.
 */
export type Screens = Readonly<Record<RouteName, (route: Route) => ReactNode>>;

/** How many things need the person, once known. */
function NeedsYouCount() {
  const needs = useNeedsYou(0);
  const count = needs.status === "loading" ? undefined : needs.data?.open.length;
  return count === undefined ? null : <span className="bz-shell-count">{count}</span>;
}

/**
 * The frame every screen shows in: the rail, the centre and Details, each a landmark of its own.
 * The centre shows the screen the page's route names, or says no screen is there. What shows at
 * each size, the shell decides (docs/app-architecture.md §7).
 */
export function Shell({ screens }: { screens: Screens }) {
  const path = usePath();
  const route = useRoute();
  useEffect(() => {
    // `/`, a trailing slash or an id spelled another way: the address bar shows the route's own.
    if (route !== undefined && pathOf(route) !== path) navigate(route, { replace: true });
  }, [path, route]);
  return (
    <div className="bz-shell">
      <nav className="bz-shell-rail" aria-label="Rail">
        <RouteLink to={{ name: "needs-you" }} className="bz-shell-rail-link">
          Needs you <NeedsYouCount />
        </RouteLink>
      </nav>
      <main className="bz-shell-centre">
        {route === undefined ? (
          <EmptyState title="Nothing is at this address.">
            <RouteLink to={HOME}>Go to Needs you</RouteLink>
          </EmptyState>
        ) : (
          screens[route.name](route)
        )}
      </main>
      <aside className="bz-shell-details" aria-label="Details" />
    </div>
  );
}
