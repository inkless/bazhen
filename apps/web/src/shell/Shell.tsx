import "@bazhen/web-ui/tokens.generated.css";
import "@bazhen/web-ui/ui.css";
import "./shell.css";
import { Button } from "@bazhen/web-ui/Button.tsx";
import { EmptyState } from "@bazhen/web-ui/EmptyState.tsx";
import { Sheet } from "@bazhen/web-ui/Sheet.tsx";
import { guardPan } from "@bazhen/web-ui/pan-guard.ts";
import { Tabs } from "@bazhen/web-ui/Tabs.tsx";
import { followViewport } from "@bazhen/web-ui/viewport.ts";
import { type ReactNode, useEffect, useRef, useState } from "react";
import { flushSync } from "react-dom";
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

/**
 * Sizes the page to the part of the window the user sees, as shell.css reads it, so a soft
 * keyboard shortens the page rather than covering its bottom. No screen holds a terminal yet, so
 * focus is never in one.
 */
function useAppViewport(): void {
  useEffect(() => {
    const root = document.documentElement;
    const focus = { events: document, inTerminal: () => false };
    const stop = followViewport(window, focus, (viewport) => {
      root.style.setProperty("--app-top", `${viewport.top}px`);
      root.style.setProperty("--app-height", `${viewport.height}px`);
      root.toggleAttribute("data-keyboard", viewport.keyboard);
      root.toggleAttribute("data-typing", viewport.typing);
    });
    return () => {
      stop();
      for (const property of ["--app-top", "--app-height"]) root.style.removeProperty(property);
      for (const flag of ["data-keyboard", "data-typing"]) root.removeAttribute(flag);
    };
  }, []);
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

/**
 * A medium window's strip beside the centre: the way to open the fleet's drawer, the fleet's
 * lamps, and the way to Needs you with its count.
 */
function Strip({ openFleet }: { openFleet: () => void }) {
  return (
    <nav className="bz-shell-strip" aria-label="Agents">
      <Button variant="quiet" onPress={openFleet}>
        Fleet
      </Button>
      <div className="bz-shell-lamps" />
      <RouteLink to={HOME} className="bz-shell-strip-needs">
        <span className="visually-hidden">Needs you </span>
        <NeedsYouCount />
      </RouteLink>
    </nav>
  );
}

/** Details: its panel or sheet's landmark, with `head` over it where it is a panel. */
function DetailsRegion({ head }: { head?: ReactNode }) {
  return (
    <aside className="bz-shell-details" aria-label="Details">
      {head}
    </aside>
  );
}

/** A compact window's tabs: Needs you, the fleet, and the screen the route names, if another. */
type Tab = "needs-you" | "fleet" | "screen";

const isTab = (id: string): id is Tab => id === "needs-you" || id === "fleet" || id === "screen";

/**
 * The frame every screen shows in: the rail, the centre and Details, each a landmark of its own,
 * laid out by the window's size class (docs/app-architecture.md §7). Large: all three side by side.
 * Large's Details can be hidden, and a button over the centre shows it again. Expanded: Details in
 * a sheet from the end. Medium: the rail too, in a drawer opened from a strip of the fleet's lamps.
 * Compact: one region at a time, under tabs, each landmark beside the tabs, not in `main`. The centre shows the screen the page's route names,
 * or says no screen is there.
 */
export function Shell({ screens }: { screens: Screens }) {
  const path = usePath();
  const route = useRoute();
  const size = useSizeClass();
  useAppViewport();
  const frame = useRef<HTMLDivElement>(null);
  // A drag over what can't scroll mustn't pan the page, as it would on a phone. Every class draws
  // the same frame element, so it is guarded once.
  useEffect(() => (frame.current === null ? undefined : guardPan(frame.current)), []);
  // Each is kept for the path it was set at, so a move shows where it went: the drawer closes,
  // and a compact window shows the screen.
  const [railOpenAt, setRailOpenAt] = useState<string | null>(null);
  const [detailsOpenAt, setDetailsOpenAt] = useState<string | null>(null);
  const [picked, setPicked] = useState<{ path: string; tab: Tab } | null>(null);
  // Hiding large's Details is a preference, not a place, so it lasts across moves.
  const [detailsHidden, setDetailsHidden] = useState(false);
  // Hiding or showing Details takes away the button pressed, so focus goes to the button that
  // undoes it rather than falling to the page.
  const hideDetails = (hidden: boolean) => {
    flushSync(() => setDetailsHidden(hidden));
    const undo = hidden ? ".bz-shell-bar .button" : ".bz-shell-details-head .button";
    frame.current?.querySelector<HTMLElement>(undo)?.focus();
  };
  const onHome = route?.name === "needs-you";
  const railOpen = railOpenAt === path;
  const detailsOpen = detailsOpenAt === path;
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

  if (size === "compact") {
    const items = [
      { id: "needs-you", label: "Needs you" },
      { id: "fleet", label: "Fleet" },
      ...(onHome
        ? []
        : [{ id: "screen", label: route === undefined ? "Not found" : TITLES[route.name] }]),
    ];
    return (
      <div ref={frame} className="bz-shell" data-size={size}>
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
          ) : (
            <>
              <main className="bz-shell-centre">
                {tab === "needs-you" ? screens["needs-you"](HOME) : centre}
              </main>
              {tab === "screen" && <DetailsRegion />}
            </>
          )}
        </Tabs>
      </div>
    );
  }

  const railInDrawer = size === "medium";
  const detailsInSheet = size !== "large";
  const detailsShown = detailsInSheet || !detailsHidden;
  return (
    <div
      ref={frame}
      className="bz-shell"
      data-size={size}
      data-details={detailsShown ? undefined : "hidden"}
    >
      {railInDrawer && <Strip openFleet={() => setRailOpenAt(path)} />}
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
        {!(detailsShown && !detailsInSheet) && (
          <div className="bz-shell-bar">
            <Button onPress={() => (detailsInSheet ? setDetailsOpenAt(path) : hideDetails(false))}>
              Details
            </Button>
          </div>
        )}
        {centre}
      </main>
      {detailsInSheet ? (
        <Sheet
          side="end"
          title="Details"
          isOpen={detailsOpen}
          onOpenChange={(open) => setDetailsOpenAt(open ? path : null)}
        >
          <DetailsRegion />
        </Sheet>
      ) : (
        detailsShown && (
          <DetailsRegion
            head={
              <div className="bz-shell-details-head">
                <h2 className="bz-shell-details-title">Details</h2>
                <Button onPress={() => hideDetails(true)}>Hide</Button>
              </div>
            }
          />
        )
      )}
    </div>
  );
}
