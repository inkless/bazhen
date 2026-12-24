import "@bazhen/web-ui/tokens.generated.css";
import "@bazhen/web-ui/ui.css";
import "./shell.css";
import { Button } from "@bazhen/web-ui/Button.tsx";
import { chordLabel } from "@bazhen/web-ui/chord.ts";
import { EmptyState } from "@bazhen/web-ui/EmptyState.tsx";
import { Icon } from "@bazhen/web-ui/Icon.tsx";
import type { IconName } from "@bazhen/web-ui/icons.generated.tsx";
import { Sheet } from "@bazhen/web-ui/Sheet.tsx";
import { Kbd } from "@bazhen/web-ui/Kbd.tsx";
import { canonical, isApple } from "@bazhen/web-ui/keys.ts";
import { Landmark } from "@bazhen/web-ui/Landmark.tsx";
import { OverlayRoot } from "@bazhen/web-ui/OverlayRoot.tsx";
import { guardPan } from "@bazhen/web-ui/pan-guard.ts";
import { Tabs } from "@bazhen/web-ui/Tabs.tsx";
import type { SizeClass } from "@bazhen/web-ui/viewport.ts";
import {
  type ComponentType,
  type ReactNode,
  type Ref,
  type RefObject,
  useEffect,
  useId,
  useMemo,
  useRef,
  useState,
} from "react";
import { flushSync } from "react-dom";
import { useKeys } from "../subjects/keys.ts";
import { useNeedsYou } from "../subjects/needs-you.ts";
import { useAppViewport } from "./app-viewport.ts";
import { ConnectionBanner, useAnotherBuildToast } from "./Connection.tsx";
import { DetailsContext, type DetailsDoor } from "./DetailsButton.tsx";
import { LiveGoTo } from "./go-to/LiveGoTo.tsx";
import { AgentKeys } from "./keys/AgentKeys.tsx";
import { AppKeysProvider, useAppBindings, useAppKey } from "./keys/AppKeys.tsx";
import { useEscaping } from "./keys/back-to-terminal.ts";
import { NOTHING_SERVED } from "./keys/bindings.ts";
import { PageKeys } from "./keys/PageKeys.tsx";
import { ShortcutList } from "./keys/ShortcutList.tsx";
import { type AppAction, chordFor } from "./keys/table.ts";
import { type Project, ProjectsProvider, useProjects } from "./project.tsx";
import { ProjectSwitcher } from "./ProjectSwitcher.tsx";
import { RailLists } from "./RailLists.tsx";
import { railStopIn } from "./rail-stop.ts";
import { navigate, RouteLink, useMove, usePath, useRoute } from "./router.tsx";
import { HOME, pathOf, type Route, type RouteName } from "./routes.ts";
import { scrollPaneIn } from "./ScrollPane.tsx";
import { useSideTabs, useSizeClass } from "./size.ts";
import { useSettingsProblemsToast } from "./settings-problems.ts";
import { ToastsProvider } from "./toasts.tsx";

export type { SizeClass };

/** What one route's screen draws, each part given the route it shows, its params included. */
export interface Screen {
  /** What fills the centre, in a window of `size`. */
  readonly centre: (route: Route, size: SizeClass) => ReactNode;
  /** What fills Details. A route without it has no Details, and nothing that opens or hides one. */
  readonly details?: (route: Route) => ReactNode;
}

/** Each route's screen, which the app hands the shell: it never imports a screen. */
export type Screens = Readonly<Record<RouteName, Screen>>;

/** Whether an overlay the shell opens is open, and what opens or closes it. */
export interface Opening {
  readonly isOpen: boolean;
  readonly onOpenChange: (isOpen: boolean) => void;
}

/** The dialog that starts an agent, as the shell opens it. */
export interface Starting extends Opening {
  /** The project it opens on, if the person asked from beside one. */
  readonly project?: Project | undefined;
  /** Closes it for the agent started: does `go`, which opens its page, and puts focus there. */
  readonly onStarted: (go: () => void) => void;
}

export interface ShellProps {
  readonly screens: Screens;
  /** The lists the rail holds, handed in as the screens are. */
  readonly rail?: ReactNode;
  /** The dialog that starts an agent, handed in as the screens are; without it nothing opens one. */
  readonly startAgent?: ComponentType<Starting> | undefined;
  readonly reload?: () => void;
  /** The settings stored on this device that can't be used, each with why. */
  readonly settingsProblems?: readonly string[];
}

/** How many things need the person, once known. */
function NeedsYouCount() {
  const needs = useNeedsYou(0);
  const count = needs.status === "loading" ? undefined : needs.data?.openCount;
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

/** The icon of each route's tab in a compact window. */
const TAB_ICONS: Readonly<Record<RouteName, IconName>> = {
  "needs-you": "diamond",
  agent: "square-terminal",
  shell: "square-terminal",
  tasks: "list-checks",
  task: "list-checks",
  settings: "settings",
};

/** A compact window's tab: its icon, with `count` on it, over its name. */
const tabLabel = (icon: IconName, name: string, count?: ReactNode) => (
  <>
    <span className="bz-shell-tab-icon">
      <Icon name={icon} />
    </span>
    <span className="tab-label">{name}</span>
    {count}
  </>
);

/** How many things need the person, on the tab that shows them; nothing at none. */
function TabCount() {
  const needs = useNeedsYou(0);
  const count = needs.status === "loading" ? undefined : needs.data?.openCount;
  if (count === undefined || count === 0) return null;
  return (
    <>
      {" "}
      <span className="bz-shell-tab-count" data-tone="attention">
        {count}
      </span>
    </>
  );
}

/** The key hint a button that does an action shows: its first key now, when it has one. */
function useHintFor() {
  const { keys } = useAppBindings();
  return (action: AppAction) => {
    const kbd = chordFor(action, keys);
    return kbd === undefined ? {} : { kbd };
  };
}

/**
 * What the rail holds: the way to Needs you, with its count; `projects` and `tasks`, the
 * switcher and the ways to Tasks and Settings where no top bar has them; and the app's `lists`, which scroll,
 * `head` in the first one's head.
 */
function RailBody({
  lists,
  projects,
  tasks,
  head,
}: {
  lists: ReactNode;
  projects?: ReactNode;
  tasks?: ReactNode;
  head?: ReactNode;
}) {
  return (
    <>
      {projects}
      <RouteLink to={{ name: "needs-you" }} className="bz-shell-rail-link">
        Needs you <NeedsYouCount />
      </RouteLink>
      {tasks}
      <RailLists head={head}>{lists}</RailLists>
    </>
  );
}

/** The mockup's mark: a square of squares, its centre open and one lit. */
function Mark() {
  return (
    <span aria-hidden="true" className="bz-shell-mark">
      {Array.from({ length: 9 }, (_, i) => (
        <span key={i} />
      ))}
    </span>
  );
}

/** The top bar's way to Tasks, its key drawn and read out as the buttons' beside it are. */
function TasksLink() {
  const { kbd } = useHintFor()("tasks");
  const id = useId();
  const hint = kbd !== undefined && canonical(kbd, "app") !== null ? kbd : undefined;
  return (
    <RouteLink
      to={{ name: "tasks" }}
      className="bz-shell-top-link"
      describedBy={hint === undefined ? undefined : id}
    >
      Tasks
      {hint !== undefined && (
        <>
          <span aria-hidden="true">
            <Kbd chord={hint} />
          </span>
          <span id={id} hidden>
            {chordLabel(hint, isApple(navigator.userAgent)).spoken}
          </span>
        </>
      )}
    </RouteLink>
  );
}

interface TopBarProps {
  readonly goTo: RefObject<HTMLButtonElement | null>;
  readonly keys: RefObject<HTMLButtonElement | null>;
  readonly openGoTo: () => void;
  readonly openKeys: () => void;
}

/** The bar over the regions, at every size but compact: the project, Tasks, Go to, the keys and Settings. */
function TopBar({ goTo, keys, openGoTo, openKeys }: TopBarProps) {
  const hintFor = useHintFor();
  return (
    <Landmark as="header" role="banner" className="bz-shell-top">
      <Mark />
      <span className="bz-shell-name">bazhen</span>
      <ProjectSwitcher opensAgent />
      <TasksLink />
      <Button ref={goTo} icon="search" {...hintFor("goto")} onPress={openGoTo}>
        Go to
      </Button>
      <Button ref={keys} icon="keyboard" {...hintFor("shortcuts")} onPress={openKeys}>
        Keys
      </Button>
      <RouteLink to={{ name: "settings" }} className="bz-shell-top-settings">
        <span className="visually-hidden">Settings</span>
        <Icon name="settings" />
      </RouteLink>
    </Landmark>
  );
}

/**
 * A medium window's strip beside the centre: the way to open the fleet's drawer, the fleet's
 * lamps, and the way to Needs you with its count.
 */
function Strip({ openFleet, fleet }: { openFleet: () => void; fleet: Ref<HTMLButtonElement> }) {
  return (
    <Landmark as="nav" role="navigation" label="Agents" className="bz-shell-strip">
      <Button ref={fleet} variant="quiet" onPress={openFleet}>
        Fleet
      </Button>
      <div className="bz-shell-lamps" />
      <RouteLink to={HOME} className="bz-shell-strip-needs">
        <span className="visually-hidden">Needs you </span>
        <NeedsYouCount />
      </RouteLink>
    </Landmark>
  );
}

/** Details, in a sheet. */
function DetailsRegion({ children }: { children: ReactNode }) {
  return (
    <Landmark as="aside" role="complementary" label="Details" className="bz-shell-details">
      <div className="bz-shell-details-body">{children}</div>
    </Landmark>
  );
}

/** A compact window's tabs: Needs you, the fleet, and the screen the route names, if another. */
type Tab = "needs-you" | "fleet" | "screen";

const isTab = (id: string): id is Tab => id === "needs-you" || id === "fleet" || id === "screen";

/**
 * The frame every screen shows in: the rail, the centre and Details, each a landmark of its own,
 * laid out by the window's size class (docs/app-architecture.md §7), and the app's keys for
 * everything in it. Large: all three side by side. Expanded: Details in a sheet from the end.
 * Medium: the rail too, in a drawer opened from a strip of the fleet's lamps. Compact: one region
 * at a time, with tabs at the foot, each landmark beside the tabs, not in `main`; a terminal's own
 * line opens its screen's Details in the screen's place. Where the rail and Details are panels, each can be hidden, and a button
 * over the centre shows it again. A route whose screen has no Details shows none. The centre shows
 * the screen the page's route names, or says no screen is there.
 */
export function Shell({
  screens,
  rail,
  startAgent,
  reload = reloadPage,
  settingsProblems = NO_PROBLEMS,
}: ShellProps) {
  const keys = useKeys();
  const served = (keys.status === "loading" ? undefined : keys.data) ?? NOTHING_SERVED;
  return (
    <OverlayRoot container={OVERLAYS}>
      <ToastsProvider>
        <AppKeysProvider served={served}>
          <ProjectsProvider>
            <AgentKeys />
            <Frame
              screens={screens}
              rail={rail}
              startAgent={startAgent}
              reload={reload}
              settingsProblems={settingsProblems}
            />
          </ProjectsProvider>
        </AppKeysProvider>
      </ToastsProvider>
    </OverlayRoot>
  );
}

const NO_PROBLEMS: readonly string[] = [];

/** Loads the page afresh, for a daemon of another build. */
const reloadPage = () => window.location.reload();

/** A region or control focus can leave or land on, as its ref holds it once drawn. */
interface Landing {
  readonly current: HTMLElement | null;
}

/** The page's element every overlay mounts in, beside the app's root (index.html). */
const OVERLAYS = "overlays";

/** Puts focus on the screen's scroll pane, or on the centre where its screen draws none. */
function landOn(centre: Landing) {
  const region = centre.current;
  if (region !== null) (scrollPaneIn(region) ?? region).focus();
}

/** The screen's region, which takes focus, or its scroll pane does, when nothing else holds it. */
function Centre({
  landing,
  children,
}: {
  landing: RefObject<HTMLElement | null>;
  children: ReactNode;
}) {
  return (
    <Landmark
      as="main"
      role="main"
      ref={landing}
      focus={() => landOn(landing)}
      tabIndex={-1}
      className="bz-shell-centre"
    >
      <ConnectionBanner />
      {children}
    </Landmark>
  );
}

/** Whether focus is on no element of the page's own: the body, where a lost focus falls. */
const onPage = () => document.activeElement === null || document.activeElement === document.body;

/**
 * Puts focus on the centre, or its screen's scroll pane, when it falls to the page. After a move, whose screen took the focused
 * control with it, at once. Otherwise once React Aria has had its turn to give it back, and only
 * when what held it last has left the page or sat in an overlay, so a click on the page's bare
 * ground keeps it there. Browsers differ on whether removing the focused element fires focusout,
 * so the frame looks after each of its draws too.
 */
function useFocusFallback(centre: Landing, path: string) {
  const last = useRef<Element | null>(null);
  const at = useRef(path);
  useEffect(() => {
    // Some engines say focus came to the body when it falls there; that isn't what held it.
    const took = (event: FocusEvent) => {
      if (event.target instanceof Element && event.target !== document.body) {
        last.current = event.target;
      }
    };
    const lost = (event: FocusEvent) => {
      if (event.relatedTarget === null) later(last, centre);
    };
    document.addEventListener("focusin", took);
    document.addEventListener("focusout", lost);
    return () => {
      document.removeEventListener("focusin", took);
      document.removeEventListener("focusout", lost);
    };
  }, [centre]);
  useEffect(() => {
    if (at.current !== path) {
      at.current = path;
      if (onPage()) landOn(centre);
    } else if (onPage()) later(last, centre);
  });
}

/**
 * Whether `element` is in an overlay that takes focus with it as it closes: a sheet, a dialog or
 * a menu. A toast stays where it is until it goes, so focus left on one that is still there is
 * where the person put it; one that has gone is caught as an element that left the page.
 */
const inOverlay = (element: Element) =>
  element.closest(".toasts") === null &&
  (document.getElementById(OVERLAYS)?.contains(element) === true ||
    element.closest(".sheet, [role=dialog], [role=alertdialog]") !== null);

/**
 * Puts focus on `centre` once React Aria has had its turn to give it back, if it is still on the
 * page and what held it `last` has left the page or sat in an overlay.
 */
function later(last: { readonly current: Element | null }, centre: Landing) {
  requestAnimationFrame(() =>
    setTimeout(() => {
      const held = last.current;
      const gone = held !== null && (!held.isConnected || inOverlay(held));
      if (gone && onPage()) landOn(centre);
    }),
  );
}

/**
 * Hides or shows a region with `set`. When the control pressed, or focus, goes with what is
 * hidden, focus moves to `landing`, read once the change is drawn, rather than falling to the
 * page; a key pressed elsewhere leaves it be.
 */
function toggle(set: () => void, leaving: Landing, landing: Landing, pressed: boolean) {
  const lost = pressed || (leaving.current?.contains(document.activeElement) ?? false);
  flushSync(set);
  if (lost) landing.current?.focus();
}

/** Where focus goes back to when a sheet a key opened closes. */
interface Back {
  current: HTMLElement | null;
}

/**
 * Opens a sheet from a key with `open`. Focus on the page moves first to `stand`, the control the
 * key stands for, so the sheet gives focus back to a control however it closes, never to the page.
 */
function openByKey(open: () => void, stand: Landing, back: Back) {
  const active = document.activeElement;
  if (!(active instanceof HTMLElement) || active === document.body) stand.current?.focus();
  back.current = document.activeElement instanceof HTMLElement ? document.activeElement : null;
  open();
}

/**
 * Closes a sheet a key opened with `close`, and gives focus back to what had it when it opened,
 * as closing it any other way does, rather than leaving it in the sheet as it slides away.
 */
function closeByKey(close: () => void, back: Back) {
  flushSync(close);
  back.current?.focus();
}

function Frame({
  screens,
  rail,
  startAgent: StartAgent,
  reload,
  settingsProblems,
}: ShellProps & Required<Pick<ShellProps, "reload" | "settingsProblems">>) {
  const hintFor = useHintFor();
  const path = usePath();
  const route = useRoute();
  const size = useSizeClass();
  useAppViewport();
  useAnotherBuildToast(reload);
  useSettingsProblemsToast(settingsProblems);
  const frame = useRef<HTMLDivElement>(null);
  // A drag over what can't scroll mustn't pan the page, as it would on a phone. Every class draws
  // the same frame element, so it is guarded once.
  useEffect(() => (frame.current === null ? undefined : guardPan(frame.current)), []);
  // Each is dropped on a move, so a move shows where it went, there and back: the drawer and the
  // sheet close, and a compact window shows the screen. A compact window's Details is kept apart
  // from the sheet, so one that grows doesn't open a modal nobody asked for.
  const [railAsked, setRailAsked] = useState(false);
  const [sheetAsked, setSheetAsked] = useState(false);
  const [inDetails, setInDetails] = useState(false);
  const [picked, setPicked] = useState<Tab | null>(null);
  const move = useMove();
  const [at, setAt] = useState(move);
  if (at !== move) {
    setAt(move);
    setRailAsked(false);
    setSheetAsked(false);
    setInDetails(false);
    setPicked(null);
  }
  // Hiding the rail or Details is a preference, not a place, so it lasts across moves.
  const [railHidden, setRailHidden] = useState(false);
  const [detailsHidden, setDetailsHidden] = useState(false);
  const [keysOpen, setKeysOpen] = useState(false);
  const [goToOpen, setGoToOpen] = useState(false);
  const [startOpen, setStartOpen] = useState(false);
  const { current } = useProjects();
  const [startIn, setStartIn] = useState<Project | undefined>();
  const openStart = (project: Project | undefined) => {
    setStartIn(project);
    setStartOpen(true);
  };
  const railRef = useRef<HTMLElement>(null);
  const details = useRef<HTMLElement>(null);
  const showRail = useRef<HTMLButtonElement>(null);
  const showDetails = useRef<HTMLButtonElement>(null);
  const hideDetailsButton = useRef<HTMLButtonElement>(null);
  const stripFleet = useRef<HTMLButtonElement>(null);
  const keysButton = useRef<HTMLButtonElement>(null);
  const goToButton = useRef<HTMLButtonElement>(null);
  const back = useRef<HTMLElement | null>(null);
  const centreRef = useRef<HTMLElement>(null);
  useFocusFallback(centreRef, path);
  const hideRail = (hidden: boolean, pressed = false) =>
    toggle(
      () => setRailHidden(hidden),
      hidden ? railRef : showRail,
      hidden ? showRail : railRef,
      pressed,
    );
  const hideDetails = (hidden: boolean, pressed = false) =>
    toggle(
      () => setDetailsHidden(hidden),
      hidden ? details : showDetails,
      hidden ? showDetails : hideDetailsButton,
      pressed,
    );
  const detailsDoor = useRef<HTMLButtonElement>(null);
  const closeDetails = useRef<HTMLButtonElement>(null);
  const door = useMemo<DetailsDoor>(
    () => ({
      open: () => toggle(() => setInDetails(true), centreRef, closeDetails, true),
      button: detailsDoor,
    }),
    [],
  );
  const leaveDetails = () => {
    flushSync(() => setInDetails(false));
    (detailsDoor.current ?? centreRef.current)?.focus();
  };
  const sideTabs = useSideTabs();
  const onHome = route?.name === "needs-you";
  const tab = picked ?? (onHome ? "needs-you" : "screen");
  useEffect(() => {
    // `/`, a trailing slash or an id spelled another way: the address bar shows the route's own.
    if (route !== undefined && pathOf(route) !== path) navigate(route, { replace: true });
  }, [path, route]);

  const compact = size === "compact";
  const railInDrawer = size === "medium";
  const detailsInSheet = size === "medium" || size === "expanded";
  const railShown = railInDrawer || !railHidden;
  const detailsOf = route === undefined ? undefined : screens[route.name].details;
  const detailsBody = route === undefined ? undefined : detailsOf?.(route);
  const hasDetails = detailsOf !== undefined;
  const detailsShown = hasDetails && (detailsInSheet || !detailsHidden);
  const detailsButton = hasDetails && (detailsInSheet || detailsHidden);
  // Open only where the window draws them as a drawer or a sheet: one kept open at another size
  // isn't drawn, so its key mustn't answer under another modal.
  const railOpen = railInDrawer && railAsked;
  const detailsOpen = hasDetails && detailsInSheet && sheetAsked;
  const toggleDrawer = () =>
    railOpen
      ? closeByKey(() => setRailAsked(false), back)
      : openByKey(() => setRailAsked(true), stripFleet, back);
  const toggleSheet = () =>
    detailsOpen
      ? closeByKey(() => setSheetAsked(false), back)
      : openByKey(() => setSheetAsked(true), showDetails, back);
  useAppKey("needs-you", () => navigate(HOME));
  useAppKey("tasks", () => navigate({ name: "tasks" }));
  useAppKey("settings", () => navigate({ name: "settings" }));
  // The key that opened a drawer or a sheet closes it from inside, as Escape does.
  useAppKey(
    "shortcuts",
    () =>
      keysOpen
        ? closeByKey(() => setKeysOpen(false), back)
        : openByKey(() => setKeysOpen(true), keysButton, back),
    keysOpen,
  );
  useAppKey(
    "agent.start",
    StartAgent &&
      (() => openByKey(() => openStart(undefined), compact ? centreRef : goToButton, back)),
  );
  const leaveStart = (go: () => void) => {
    flushSync(() => {
      setStartOpen(false);
      go();
    });
    // Else React Aria gives it back to what opened the dialog.
    landOn(centreRef);
  };
  const closeGoTo = () => closeByKey(() => setGoToOpen(false), back);
  useAppKey(
    "goto",
    () =>
      goToOpen
        ? closeGoTo()
        : openByKey(() => setGoToOpen(true), compact ? centreRef : goToButton, back),
    goToOpen,
  );
  useAppKey("fleet.focus", () => {
    // Each change is drawn before focus moves, so the rail it lands on is there.
    if (railInDrawer) openByKey(() => flushSync(() => setRailAsked(true)), stripFleet, back);
    else if (compact) flushSync(() => setPicked("fleet"));
    else flushSync(() => setRailHidden(false));
    const region = railRef.current;
    if (region !== null) (railStopIn(region) ?? region).focus();
  });
  useAppKey(
    "fleet.toggle",
    compact ? undefined : () => (railInDrawer ? toggleDrawer() : hideRail(railShown)),
    railOpen,
  );
  useAppKey(
    "details.toggle",
    compact || !hasDetails
      ? undefined
      : () => (detailsInSheet ? toggleSheet() : hideDetails(detailsShown)),
    detailsOpen,
  );

  const backToTerminal = useRef(() => false);
  const showScreen = () => {
    setPicked(null);
    setInDetails(false);
  };
  const escaping = useEscaping();
  /** The drawer covers the page alone, so the Escape that closes it goes to the terminal too. */
  const openDrawer = (open: boolean) => {
    if (open || !escaping.current) {
      setRailAsked(open);
      return;
    }
    flushSync(() => setRailAsked(false));
    backToTerminal.current();
  };

  const centre =
    route === undefined ? (
      <EmptyState title="Nothing is at this address.">
        <RouteLink to={HOME}>Go to Needs you</RouteLink>
      </EmptyState>
    ) : (
      screens[route.name].centre(route, size)
    );
  const shortcuts = (
    <ShortcutList
      isOpen={keysOpen}
      onOpenChange={setKeysOpen}
      side={compact ? "bottom" : "end"}
      platformChoice={!compact}
    />
  );
  const overlays = (
    <>
      {shortcuts}
      <PageKeys show={showScreen} backRef={backToTerminal} />
      <LiveGoTo
        isOpen={goToOpen}
        onOpenChange={setGoToOpen}
        close={closeGoTo}
        opensAgent={!compact}
      />
      {StartAgent && (
        <StartAgent
          isOpen={startOpen}
          onOpenChange={setStartOpen}
          onStarted={leaveStart}
          project={startIn}
        />
      )}
    </>
  );

  const startButton = StartAgent && (
    <Button
      size="sm"
      aria-label="Start an agent"
      {...hintFor("agent.start")}
      onPress={() => openStart(current)}
    >
      + Agent
    </Button>
  );

  if (compact) {
    const items = [
      { id: "needs-you", label: tabLabel(TAB_ICONS["needs-you"], "Needs you", <TabCount />) },
      { id: "fleet", label: tabLabel("menu", "Fleet") },
      ...(onHome
        ? []
        : [
            {
              id: "screen",
              label:
                route === undefined
                  ? tabLabel("circle-alert", "Not found")
                  : tabLabel(TAB_ICONS[route.name], TITLES[route.name]),
            },
          ]),
    ];
    return (
      <div ref={frame} className="bz-shell" data-size={size}>
        <Tabs
          label="Regions"
          items={items}
          selected={tab}
          onSelect={(id) => isTab(id) && setPicked(id)}
          orientation={sideTabs ? "vertical" : "horizontal"}
        >
          {tab === "fleet" ? (
            <Landmark
              as="nav"
              role="navigation"
              label="Rail"
              ref={railRef}
              tabIndex={-1}
              className="bz-shell-rail"
            >
              <RailBody
                lists={rail}
                head={startButton && <span className="bz-shell-rail-keys">{startButton}</span>}
                projects={<ProjectSwitcher opensAgent={false} />}
                tasks={
                  <>
                    <RouteLink to={{ name: "tasks" }} className="bz-shell-rail-link">
                      Tasks
                    </RouteLink>
                    <RouteLink to={{ name: "settings" }} className="bz-shell-rail-link">
                      Settings
                    </RouteLink>
                  </>
                }
              />
            </Landmark>
          ) : tab === "screen" && hasDetails && inDetails ? (
            <Landmark as="aside" role="complementary" label="Details" className="bz-shell-details">
              <div className="bz-shell-details-head">
                <h2 className="bz-shell-details-title">Details</h2>
                <Button size="sm" ref={closeDetails} onPress={leaveDetails}>
                  Close
                </Button>
              </div>
              <div className="bz-shell-details-body">{detailsBody}</div>
            </Landmark>
          ) : (
            <Centre landing={centreRef}>
              {tab === "needs-you" ? (
                screens["needs-you"].centre(HOME, size)
              ) : (
                <DetailsContext value={hasDetails ? door : null}>{centre}</DetailsContext>
              )}
            </Centre>
          )}
        </Tabs>
        {overlays}
      </div>
    );
  }

  /**
   * Opens an overlay with focus on `control`, for the overlay to give it back to. That is kept as a
   * key keeps it, so closing the overlay as its key does, as a pick in Go to does, goes back there.
   */
  const openFrom = (control: Landing, open: (isOpen: boolean) => void) => {
    control.current?.focus();
    back.current = control.current;
    open(true);
  };
  /** The drawer closes under the list, so focus waits on the button that reopens the drawer. */
  const openKeysFromDrawer = () => {
    flushSync(() => setRailAsked(false));
    openFrom(stripFleet, setKeysOpen);
  };
  const railRegion = (
    <Landmark
      as="nav"
      role="navigation"
      label="Rail"
      ref={railRef}
      tabIndex={-1}
      className="bz-shell-rail"
    >
      <RailBody
        lists={rail}
        head={
          (startButton || railInDrawer) && (
            <span className="bz-shell-rail-keys">
              {startButton}
              {railInDrawer && (
                <Button size="sm" onPress={openKeysFromDrawer}>
                  Keys
                </Button>
              )}
            </span>
          )
        }
      />
    </Landmark>
  );
  return (
    <div
      ref={frame}
      className="bz-shell"
      data-size={size}
      data-rail={railShown ? undefined : "hidden"}
      data-details={detailsShown ? undefined : "hidden"}
    >
      <TopBar
        goTo={goToButton}
        keys={keysButton}
        openGoTo={() => openFrom(goToButton, setGoToOpen)}
        openKeys={() => openFrom(keysButton, setKeysOpen)}
      />
      {railInDrawer && <Strip openFleet={() => setRailAsked(true)} fleet={stripFleet} />}
      {railInDrawer ? (
        <Sheet side="start" title="Fleet" isOpen={railOpen} onOpenChange={openDrawer}>
          {railRegion}
        </Sheet>
      ) : (
        railShown && railRegion
      )}
      <Centre landing={centreRef}>
        {(!railShown || detailsButton) && (
          <div className="bz-shell-bar">
            {!railShown && (
              <Button
                ref={showRail}
                {...hintFor("fleet.toggle")}
                onPress={() => hideRail(false, true)}
              >
                Fleet
              </Button>
            )}
            {detailsButton && (
              <Button
                ref={showDetails}
                {...hintFor("details.toggle")}
                onPress={() => (detailsInSheet ? setSheetAsked(true) : hideDetails(false, true))}
              >
                Details
              </Button>
            )}
          </div>
        )}
        {centre}
      </Centre>
      {detailsInSheet
        ? hasDetails && (
            <Sheet
              side="end"
              title="Details"
              isOpen={detailsOpen}
              onOpenChange={(open) => setSheetAsked(open)}
            >
              <DetailsRegion>{detailsBody}</DetailsRegion>
            </Sheet>
          )
        : detailsShown && (
            <Landmark
              as="aside"
              role="complementary"
              label="Details"
              ref={details}
              className="bz-shell-details"
            >
              <div className="bz-shell-details-head">
                <h2 className="bz-shell-details-title">Details</h2>
                <Button
                  ref={hideDetailsButton}
                  {...hintFor("details.toggle")}
                  onPress={() => hideDetails(true, true)}
                >
                  Hide
                </Button>
              </div>
              <div className="bz-shell-details-body">{detailsBody}</div>
            </Landmark>
          )}
      {overlays}
    </div>
  );
}
