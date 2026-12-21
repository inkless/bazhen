import "@bazhen/web-ui/tokens.generated.css";
import "@bazhen/web-ui/ui.css";
import "./shell.css";
import { Button } from "@bazhen/web-ui/Button.tsx";
import { EmptyState } from "@bazhen/web-ui/EmptyState.tsx";
import { Sheet } from "@bazhen/web-ui/Sheet.tsx";
import { Tabs } from "@bazhen/web-ui/Tabs.tsx";
import { type ReactNode, useEffect, useState } from "react";
import { useNeedsYou } from "../subjects/needs-you.ts";
import { navigate, RouteLink, usePath, useRoute } from "./router.tsx";
import { HOME, pathOf, type Route, type RouteName } from "./routes.ts";
import { useSizeClass } from "./size.ts";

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

/** What each route's screen is called, where the shell names it: a compact window's tab. */
const TITLES: Readonly<Record<RouteName, string>> = {
  "needs-you": "Needs you",
  agent: "Agent",
  shell: "Shell",
  tasks: "Tasks",
  task: "Task",
  settings: "Settings",
};

/** What the rail holds: the way to Needs you, with its count, and the fleet's place. */
function RailBody() {
  return (
    <>
      <RouteLink to={{ name: "needs-you" }} className="bz-shell-rail-link">
        Needs you <NeedsYouCount />
      </RouteLink>
      <div className="bz-shell-fleet" />
    </>
  );
}

/** A compact window's tabs: Needs you, the fleet, and the screen the route names, if another. */
type Tab = "needs-you" | "fleet" | "screen";

const isTab = (id: string): id is Tab => id === "needs-you" || id === "fleet" || id === "screen";

/**
 * The frame every screen shows in: the rail, the centre and Details, each a landmark of its own,
 * laid out by the window's size class (design-system.md §10). Large: all three side by side.
 * Expanded: Details in a sheet from the end. Medium: the rail too, in a drawer from the start.
 * Compact: one region at a time, under tabs. The centre shows the screen the page's route names,
 * or says no screen is there.
 */
export function Shell({ screens }: { screens: Screens }) {
  const path = usePath();
  const route = useRoute();
  const size = useSizeClass();
  const [detailsOpen, setDetailsOpen] = useState(false);
  // Each is kept for the path it was set at, so a move shows where it went: the drawer closes,
  // and a compact window shows the screen.
  const [railOpenAt, setRailOpenAt] = useState<string | null>(null);
  const [picked, setPicked] = useState<{ path: string; tab: Tab } | null>(null);
  const onHome = route?.name === "needs-you";
  const railOpen = railOpenAt === path;
  const tab = picked?.path === path ? picked.tab : onHome ? "needs-you" : "screen";
  useEffect(() => {
    // `/`, a trailing slash or an id spelled another way: the address bar shows the route's own.
    if (route !== undefined && pathOf(route) !== path) navigate(route, { replace: true });
  }, [path, route]);

  const centre =
    route === undefined ? (
      <EmptyState title="Nothing is at this address.">
        <RouteLink to={HOME}>Go to Needs you</RouteLink>
      </EmptyState>
    ) : (
      screens[route.name](route)
    );
  const details = <aside className="bz-shell-details" aria-label="Details" />;

  if (size === "compact") {
    const items = [
      { id: "needs-you", label: "Needs you" },
      { id: "fleet", label: "Fleet" },
      ...(onHome
        ? []
        : [{ id: "screen", label: route === undefined ? "Not found" : TITLES[route.name] }]),
    ];
    return (
      <div className="bz-shell" data-size={size}>
        <main className="bz-shell-centre">
          <Tabs
            label="Regions"
            items={items}
            selected={tab}
            onSelect={(id) => isTab(id) && setPicked({ path, tab: id })}
          >
            {tab === "fleet" ? (
              <nav className="bz-shell-rail" aria-label="Rail">
                <RailBody />
              </nav>
            ) : tab === "needs-you" ? (
              screens["needs-you"](HOME)
            ) : (
              <>
                {centre}
                {details}
              </>
            )}
          </Tabs>
        </main>
      </div>
    );
  }

  const railInDrawer = size === "medium";
  const detailsInSheet = size !== "large";
  return (
    <div className="bz-shell" data-size={size}>
      {railInDrawer ? (
        <Sheet
          side="start"
          title="Fleet"
          isOpen={railOpen}
          onOpenChange={(open) => setRailOpenAt(open ? path : null)}
        >
          <nav className="bz-shell-rail" aria-label="Rail">
            <RailBody />
          </nav>
        </Sheet>
      ) : (
        <nav className="bz-shell-rail" aria-label="Rail">
          <RailBody />
        </nav>
      )}
      <main className="bz-shell-centre">
        {(railInDrawer || detailsInSheet) && (
          <div className="bz-shell-bar">
            {railInDrawer && <Button onPress={() => setRailOpenAt(path)}>Fleet</Button>}
            {detailsInSheet && <Button onPress={() => setDetailsOpen(true)}>Details</Button>}
          </div>
        )}
        {centre}
      </main>
      {detailsInSheet ? (
        <Sheet side="end" title="Details" isOpen={detailsOpen} onOpenChange={setDetailsOpen}>
          {details}
        </Sheet>
      ) : (
        details
      )}
    </div>
  );
}
