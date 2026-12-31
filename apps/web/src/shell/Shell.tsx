import "@bazhen/web-ui/tokens.generated.css";
import "@bazhen/web-ui/ui.css";
import "./links.css";
import "./shell.css";
import "./panel-room.css";
import { Button } from "@bazhen/web-ui/Button.tsx";
import { chordLabel } from "@bazhen/web-ui/chord.ts";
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
  type RefObject,
  useEffect,
  useId,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
} from "react";
import { flushSync } from "react-dom";
import { useKeys } from "../subjects/keys.ts";
import { useOpenCount } from "../subjects/needs-you.ts";
import { usePageLayout } from "../subjects/page-layout.ts";
import { standing, usePanels } from "../subjects/panels.ts";
import type { ProjectRow } from "../subjects/projects.ts";
import { useAppViewport } from "./app-viewport.ts";
import { type Beginning, BeginningContext, useIsEmpty } from "./beginning.ts";
import {
  ConnectionBanner,
  type Renewal,
  useAnotherBuildToast,
  useReload,
  useRenewal,
} from "./Connection.tsx";
import { DetailsContext, DetailsTabContext } from "./DetailsButton.tsx";
import { type ConfigAsk, ConfigAskContext, FrameContext, type FrameWays } from "./frame.ts";
import { LiveGoTo } from "./go-to/LiveGoTo.tsx";
import { SettingsLink } from "./IconLink.tsx";
import { AgentKeys } from "./keys/AgentKeys.tsx";
import { AppKeysProvider, useAppKey } from "./keys/AppKeys.tsx";
import { useEscaping } from "./keys/back-to-terminal.ts";
import { NOTHING_SERVED } from "./keys/bindings.ts";
import { useHintFor } from "./keys/hint.ts";
import { PageKeys } from "./keys/PageKeys.tsx";
import { ProjectKeys } from "./keys/ProjectKeys.tsx";
import { ShortcutList } from "./keys/ShortcutList.tsx";
import type { AppAction } from "./keys/table.ts";
import { NewProjectContext } from "./new-project.ts";
import { type Project, ProjectsProvider, useProjects } from "./project.tsx";
import { firstWayIn, PageLink, PageMessage } from "./PageMessage.tsx";
import { PanelButton } from "./PanelButton.tsx";
import { PanelCorner } from "./PanelCorner.tsx";
import { PanelRoom } from "./PanelRoom.tsx";
import { ProjectSwitcher } from "./ProjectSwitcher.tsx";
import { RailLists } from "./RailLists.tsx";
import { PanelEdge, usePanel, useRoom } from "./right-panel.tsx";
import {
  hideFile,
  navigate,
  recallFile,
  RouteLink,
  useMove,
  usePath,
  useRoute,
} from "./router.tsx";
import { HOME, parseRoute, pathOf, type Route, type RouteName } from "./routes.ts";
import { DETAILS_PANE, scrollPaneIn } from "./ScrollPane.tsx";
import { useSizeClass } from "./size.ts";
import { useSettingsProblemsToast } from "./settings-problems.ts";
import { StartFormContext } from "./start-form.ts";
import { focusOpened, focusSearchOf, terminalAt } from "./terminal-focus.ts";
import { ToastsProvider } from "./toasts.tsx";

export type { SizeClass };

/** What one route's screen draws, each part given the route it shows, its params included. */
export interface Screen {
  /** What fills the centre, in a window of `size`. */
  readonly centre: (route: Route, size: SizeClass) => ReactNode;
  /**
   * What fills Details, in a window of `size`. A route without it has no Details, and nothing that
   * opens or hides one; nor has a screen that draws `NoDetails`. A screen with Details draws the way
   * to them, on its `ScreenLine`, by `DetailsButton`.
   */
  readonly details?: (route: Route, size: SizeClass) => ReactNode;
  /** Set where the screen has tabs in a compact window, of which it draws Details as the last. */
  readonly hasTabs?: true;
  /** Set where the screen goes without the rail, and so without all that opens or hides it. */
  readonly noRail?: true;
}

/** Each route's screen, which the app hands the shell: it never imports a screen. */
export type Screens = Readonly<Record<RouteName, Screen>>;

/** Whether an overlay the shell opens is open, and what opens or closes it. */
export interface Opening {
  readonly isOpen: boolean;
  readonly onOpenChange: (isOpen: boolean) => void;
}

/** The form that makes a project, as the shell opens it. */
export interface Making extends Opening {
  /** Closes it for the project made, which becomes the current one. */
  readonly onMade: (project: ProjectRow) => void;
}

/** The dialog that starts an agent, as the shell opens it. */
export interface Starting extends Opening {
  /** The project it opens on, if the person asked from beside one. */
  readonly project?: Project | undefined;
  /** Whether it asks for the project before anything else, as there are several and none is meant. */
  readonly asksProject?: boolean;
  /** Closes it for the agent started: does `go`, which opens its page, and puts focus there. */
  readonly onStarted: (go: () => void) => void;
  /** Goes to read what the preset `key` says, or what every one does, keeping what is filled in. */
  readonly onRead: (key: string | undefined) => void;
  /** Whether it is out of the way for that reading, still holding what is filled in. */
  readonly isAside: boolean;
}

export interface ShellProps {
  readonly screens: Screens;
  /** The lists the rail holds, handed in as the screens are. */
  readonly rail?: ReactNode;
  /** What binds the screens' keys that work on every page, handed in the same way; it draws nothing. */
  readonly screenKeys?: ReactNode;
  /** The dialog that starts an agent, handed in as the screens are; without it nothing opens one. */
  readonly startAgent?: ComponentType<Starting> | undefined;
  /** The form that makes a project, handed in the same way; without it nothing opens one. */
  readonly newProject?: ComponentType<Making> | undefined;
  readonly reload?: () => void;
  /** The settings stored on this device that can't be used, each with why. */
  readonly settingsProblems?: readonly string[];
}

/** What each route's screen is called, where the shell names it: a compact window's tab. */
const TITLES: Readonly<Record<RouteName, string>> = {
  "needs-you": "Needs you",
  agent: "Agent",
  shell: "Shell",
  tasks: "Tasks",
  task: "Task",
  "task-file": "File",
  notebook: "Notebook",
  "notebook-file": "Notebook",
  "notebook-folder": "Notebook",
  settings: "Settings",
  spending: "Settings",
  presets: "Settings",
};

/** The icon of each route's tab in a compact window. */
const TAB_ICONS: Readonly<Record<RouteName, IconName>> = {
  "needs-you": "diamond",
  agent: "square-terminal",
  shell: "square-terminal",
  tasks: "list-checks",
  task: "list-checks",
  "task-file": "list-checks",
  notebook: "book-open",
  "notebook-file": "book-open",
  "notebook-folder": "book-open",
  settings: "settings",
  spending: "settings",
  presets: "settings",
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
  const count = useOpenCount();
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

interface TopLinkProps {
  readonly to: Route;
  /** What its key does, which is to go there. */
  readonly action: AppAction;
  readonly className?: string;
  /** The page is of what it leads to, though not that page itself. */
  readonly isWithin?: boolean;
  readonly children: ReactNode;
}

/** A way the top bar has to a screen, its key drawn and read out as the buttons' beside it are. */
function TopLink({
  to,
  action,
  className = "bz-shell-top-link",
  isWithin = false,
  children,
}: TopLinkProps) {
  const hintFor = useHintFor();
  const { kbd } = hintFor(action);
  const id = useId();
  const hint = kbd !== undefined && canonical(kbd, "app") !== null ? kbd : undefined;
  return (
    <RouteLink
      to={to}
      className={className}
      describedBy={hint === undefined ? undefined : id}
      isWithin={isWithin}
    >
      {children}
      {hint !== undefined && (
        <>
          <span aria-hidden="true" className="bz-shell-top-key">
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

/** The top bar's way to Needs you, filled and with how many there are while anything is open. */
function NeedsYouLink() {
  const count = useOpenCount() ?? 0;
  const way = { to: HOME, action: "needs-you" } as const;
  if (count === 0) return <TopLink {...way}>Needs you</TopLink>;
  return (
    <TopLink {...way} className="bz-shell-top-needs">
      <span aria-hidden="true" className="bz-shell-top-mark" />
      Needs you <span className="bz-shell-top-count">{count}</span>
    </TopLink>
  );
}

interface TopBarProps {
  readonly goTo: RefObject<HTMLButtonElement | null>;
  readonly keys: RefObject<HTMLButtonElement | null>;
  readonly openGoTo: () => void;
  readonly openKeys: () => void;
  readonly onNewProject: (() => void) | undefined;
  readonly switching: Opening;
  /** What shows and hides the rail, on a screen with one. */
  readonly fleet: ReactNode;
}

/** The bar over the regions, at every size but compact: the fleet, the project, Needs you, Tasks, Notebook, Go to, the keys and Settings. */
function TopBar({ goTo, keys, openGoTo, openKeys, onNewProject, switching, fleet }: TopBarProps) {
  const hintFor = useHintFor();
  const at = useRoute()?.name;
  return (
    <Landmark as="header" role="banner" className="bz-shell-top">
      {fleet}
      <ProjectSwitcher isCompact={false} {...switching} onNew={onNewProject} />
      <NeedsYouLink />
      <TopLink to={{ name: "tasks" }} action="tasks" isWithin={at === "task"}>
        Tasks
      </TopLink>
      <TopLink to={NOTEBOOK} action="notebook" isWithin={isInNotebook(at)}>
        Notebook
      </TopLink>
      <Button ref={goTo} icon="search" {...hintFor("goto")} onPress={openGoTo}>
        Go to
      </Button>
      <Button ref={keys} icon="keyboard" {...hintFor("shortcuts")} onPress={openKeys}>
        Keys
      </Button>
      <SettingsLink />
    </Landmark>
  );
}

/** A compact window's tabs: `screen` is of any page the others don't show, as an agent's. */
type Tab = "needs-you" | "fleet" | "screen" | "tasks" | "notebook";

const NOTEBOOK: Route = { name: "notebook" };

/** The page each tab with one of its own goes to. */
const TAB_PAGES: Readonly<Record<string, Route>> = { tasks: { name: "tasks" }, notebook: NOTEBOOK };

/** Whether it is a page of the Notebook's, though not its first. */
const isInNotebook = (name: RouteName | undefined) =>
  name === "notebook-file" || name === "notebook-folder";

/** The tab the page's own screen is under. */
function tabOf(route: Route | undefined): Tab {
  if (route?.name === "needs-you") return "needs-you";
  if (route?.name === "notebook" || isInNotebook(route?.name)) return "notebook";
  const isTasks = route?.name === "tasks" || route?.name === "task" || route?.name === "task-file";
  return isTasks ? "tasks" : "screen";
}

/**
 * The frame every screen shows in: the rail, the centre and Details, each a landmark of its own,
 * laid out by the window's size class (docs/app-architecture.md §7), and the app's keys for
 * everything in it. Large and expanded: the rail beside the screen. Medium: the rail is out of the
 * way, in a drawer. At each of these a button in the top bar shows and hides the rail, and one on the
 * screen's line Details, which start under that line: beside the screen, where their edge resizes
 * them, or in its place without the room for both (right-panel.tsx). Compact: one region at a time, with tabs
 * at the foot, each landmark beside the tabs, not in `main`; a terminal's own line opens its
 * screen's Details in the screen's place. A route whose screen has no Details shows none, and one
 * whose screen goes without the rail shows no rail or drawer. The centre shows
 * the screen the page's route names, or says no screen is there.
 */
export function Shell({
  screens,
  rail,
  screenKeys,
  startAgent,
  newProject,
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
            {screenKeys}
            <Frame
              screens={screens}
              rail={rail}
              startAgent={startAgent}
              newProject={newProject}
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

/** Puts focus on the screen's scroll pane or its message's first way on, or else on the centre. */
function landOn(centre: Landing) {
  const region = centre.current;
  if (region === null) return;
  // Details are in the centre too, and aren't where to land.
  const screen = region.querySelector<HTMLElement>(":scope > * > .bz-shell-screen") ?? region;
  (scrollPaneIn(screen) ?? firstWayIn(screen) ?? region).focus();
}

/** The screen's region, which takes focus, or its scroll pane does, when nothing else holds it. */
function Centre({
  landing,
  renewal,
  children,
}: {
  landing: RefObject<HTMLElement | null>;
  renewal: Renewal;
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
      <ConnectionBanner renewal={renewal} />
      {children}
    </Landmark>
  );
}

/** Whether focus is on no element of the page's own: the body, where a lost focus falls. */
const onPage = () => document.activeElement === null || document.activeElement === document.body;

/**
 * Puts focus on the centre, or its screen's scroll pane, when it falls to the page. After a move, whose
 * screen took the focused control with it, at once, and also where it was on the centre itself, as while
 * the screen before still loaded: that is on nothing of the new one. Otherwise once React Aria has had its turn to give it back, and only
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
      if (onPage() || document.activeElement === centre.current) landOn(centre);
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
 * Hides or shows a region with `set`. Focus that goes with what is hidden moves to `landing` rather
 * than falling to the page; focus anywhere else stays, as a terminal's does.
 */
function toggle(set: () => void, landing: Landing) {
  const had = document.activeElement;
  flushSync(set);
  if (had?.isConnected === false) landing.current?.focus({ preventScroll: true });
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

interface FileInAddress {
  readonly route: Route | undefined;
  /** Where Details stand: in place of the screen, beside it or over it; null until that is known. */
  readonly place: "alone" | "beside" | "over" | null;
  /** Whether the person has Details open. */
  readonly isShown: boolean;
  /** Whether they are open once what a move hides is hidden. */
  readonly isOpenNow: () => boolean;
  /** Opens Details, if they aren't, once what a move hides is hidden. */
  readonly show: () => void;
}

/**
 * Has the address of a file in an agent's Details say what is seen: coming to it opens Details, and
 * hiding them leaves it for the agent's own, so that a reload shows the same. Details that only give
 * way to a narrower room keep it, as they come back with it. At the agent's own address, the file
 * last open in them is open again once they are.
 */
function useFileInAddress({ route, place, isShown, isOpenNow, show }: FileInAddress) {
  const path = route && pathOf(route);
  const seen = useRef<{ path?: string | undefined; place?: string; isShown?: boolean }>({});
  useLayoutEffect(() => {
    if (place === null) return;
    const was = seen.current;
    seen.current = { path, place, isShown };
    if (route?.name !== "agent") return;
    if (route.file === undefined) {
      if (isOpenNow()) recallFile(route.id);
    } else if (was.path !== path || (was.place === "alone") !== (place === "alone")) show();
    else if (was.place === place && was.isShown === true && !isShown) {
      hideFile(route.id);
    }
  });
}

function Frame({
  screens,
  rail,
  startAgent: StartAgent,
  newProject: NewProject,
  reload: load,
  settingsProblems,
}: ShellProps & Required<Pick<ShellProps, "reload" | "settingsProblems">>) {
  const hintFor = useHintFor();
  const path = usePath();
  const route = useRoute();
  const size = useSizeClass();
  useAppViewport();
  const reload = useReload(load);
  useAnotherBuildToast(reload);
  useSettingsProblemsToast(settingsProblems);
  const frame = useRef<HTMLDivElement>(null);
  // A drag over what can't scroll mustn't pan the page, as it would on a phone. Every class draws
  // the same frame element, so it is guarded once.
  useEffect(() => (frame.current === null ? undefined : guardPan(frame.current)), []);
  // Each is dropped on a move, so a move shows where it went, there and back: the drawer closes, no
  // panel covers the screen, and a compact window shows the screen.
  const [railAsked, setRailAsked] = useState(false);
  const [picked, setPicked] = useState<"needs-you" | "fleet" | null>(null);
  const [startOpen, setStartOpen] = useState(false);
  /** The path the start form was left at to read what presets say, while the person reads. */
  const [readingFrom, setReadingFrom] = useState<string | undefined>();
  const renewal = useRenewal(reload, readingFrom !== undefined);
  const { current: panelsNow, uncover } = usePanels();
  const move = useMove();
  const uncoveredAt = useRef(move);
  useLayoutEffect(() => {
    if (uncoveredAt.current === move) return;
    uncoveredAt.current = move;
    uncover();
  }, [move, uncover]);
  const [at, setAt] = useState(move);
  if (at !== move) {
    setAt(move);
    setRailAsked(false);
    setPicked(null);
    if (readingFrom !== undefined && route?.name !== "presets") {
      setReadingFrom(undefined);
      if (path !== readingFrom) setStartOpen(false);
    }
  }
  /** The agent or shell opened last, which a compact window keeps a tab for. */
  const [last, setLast] = useState<Route | undefined>();
  if (last !== route && (route?.name === "agent" || route?.name === "shell")) setLast(route);
  // Hiding the rail is a preference, not a place, so it lasts across moves.
  const [railHidden, setRailHidden] = useState(false);
  const [keysOpen, setKeysOpen] = useState(false);
  const [goToOpen, setGoToOpen] = useState(false);
  const [newOpen, setNewOpen] = useState(false);
  const [switcherOpen, setSwitcherOpen] = useState(false);
  const switching: Opening = { isOpen: switcherOpen, onOpenChange: setSwitcherOpen };
  const { all, shown: listed, startsIn, add } = useProjects();
  const [startIn, setStartIn] = useState<Project | undefined>();
  const [asksProject, setAsksProject] = useState(false);
  const openStart = (project: Project | undefined, asks = false) => {
    setReadingFrom(undefined);
    setStartIn(project);
    setAsksProject(asks);
    setStartOpen(true);
  };
  /** Starts one beside what the rail shows: with all shown and no agent open, it asks in which. */
  const startHere = () =>
    openStart(startsIn, listed !== undefined && listed === all && startsIn === undefined);
  const railRef = useRef<HTMLElement>(null);
  const fleetButton = useRef<HTMLButtonElement>(null);
  const detailsButton = useRef<HTMLButtonElement>(null);
  const detailsRef = useRef<HTMLElement>(null);
  const keysButton = useRef<HTMLButtonElement>(null);
  const goToButton = useRef<HTMLButtonElement>(null);
  const startFirst = useRef<HTMLButtonElement>(null);
  const back = useRef<HTMLElement | null>(null);
  const centreRef = useRef<HTMLElement>(null);
  useFocusFallback(centreRef, path);
  /** How many parts of the screen say it has nothing for Details. */
  const [bare, setBare] = useState(0);
  const compact = size === "compact";
  const ways = useMemo<FrameWays>(
    () => ({
      dropDetails: () => {
        setBare((n) => n + 1);
        uncover();
        return () => setBare((n) => n - 1);
      },
      leaveDetails: uncover,
      showFleet: compact
        ? () => {
            flushSync(() => setPicked("fleet"));
            frame.current
              ?.querySelector<HTMLElement>('[role="tab"][aria-selected="true"]')
              ?.focus();
          }
        : null,
    }),
    [compact, uncover],
  );
  const ownTab = tabOf(route);
  const tab = picked ?? ownTab;
  useEffect(() => {
    // `/`, a trailing slash or an id spelled another way: the address bar shows the route's own.
    if (route !== undefined && pathOf(route) !== path) navigate(route, { replace: true });
  }, [path, route]);

  // A window that grows or shrinks past compact draws another switcher, with its dialog closed.
  const [wasCompact, setWasCompact] = useState(compact);
  if (wasCompact !== compact) {
    setWasCompact(compact);
    setSwitcherOpen(false);
  }
  const hasRail = route === undefined || screens[route.name].noRail !== true;
  const railInDrawer = hasRail && size === "medium";
  const pageLayout = usePageLayout();
  /** What the person has around the page of the Notebook they focus on; null on any other screen. */
  const around = route?.name === "notebook-file" && !railInDrawer ? pageLayout.focus : null;
  const railShown = hasRail && !railInDrawer && (around?.rail ?? !railHidden);
  const showRail = around === null ? (is: boolean) => setRailHidden(!is) : pageLayout.showRail;
  const detailsOf = route === undefined ? undefined : screens[route.name].details;
  const detailsBody = route !== undefined && (
    <FrameContext value={ways}>{detailsOf?.(route, size)}</FrameContext>
  );
  const hasDetails = detailsOf !== undefined && bare === 0;
  // What a terminal and its panels fill, but for a banner over them: here before they are.
  const [filled, setFilled] = useState<HTMLElement | null>(null);
  useLayoutEffect(() => setFilled(compact ? null : centreRef.current), [compact]);
  const room = useRoom(filled);
  const inRight = usePanel("details", room, { isUsual: size === "large" });
  const detailsShown = hasDetails && inRight.isShown;
  const detailsSeen = detailsShown && inRight.isSeen;
  const beside = inRight.hasRoom ? "beside" : "over";
  const isOpenNow = () => {
    const { hasRoom } = inRight;
    return standing(panelsNow(), "details", { hasRoom, isUsual: size === "large" }).isShown;
  };
  useFileInAddress({
    route,
    place: compact ? "alone" : filled && beside,
    isShown: inRight.isShown,
    isOpenNow,
    show: () => {
      const { over } = panelsNow();
      const isUnder = over !== null && over.panel !== "details";
      if (!isOpenNow() || isUnder) inRight.open();
    },
  });
  // One that grows doesn't cover the screen with what filled a phone's.
  const isGrown = useRef(!compact);
  useLayoutEffect(() => {
    const grew = !compact && !isGrown.current;
    isGrown.current = !compact;
    if (grew && inRight.isFull) uncover();
  });
  const isTab = compact && route !== undefined && screens[route.name].hasTabs === true;
  // Open only where the window draws it as a drawer: one kept open at another size isn't drawn, so
  // its key mustn't answer under another modal.
  const railOpen = railInDrawer && railAsked;
  const toggleDrawer = () =>
    railOpen
      ? closeByKey(() => setRailAsked(false), back)
      : openByKey(() => setRailAsked(true), fleetButton, back);
  const toggleRail = () =>
    railInDrawer ? toggleDrawer() : toggle(() => showRail(!railShown), fleetButton);
  const toggleDetails = () => {
    if (isTab) {
      const had = document.activeElement;
      flushSync(detailsSeen ? inRight.close : inRight.open);
      if (detailsSeen) focusOpened(route);
      else if (had?.isConnected === false) detailsRef.current?.focus();
      return;
    }
    const terminal = route && terminalAt(route);
    const covers = !detailsSeen && !inRight.hasRoom;
    const isHidden = covers && document.activeElement?.closest(".bz-shell-screen") != null;
    toggle(detailsSeen ? inRight.close : inRight.open, {
      get current() {
        return covers
          ? detailsRef.current
          : (terminal ?? detailsButton.current ?? centreRef.current);
      },
    });
    if (isHidden) detailsRef.current?.focus();
  };
  useAppKey("needs-you", () => {
    flushSync(() => navigate(HOME));
    // The cursor stays where it is seen in the list, as in a box, which the browser alone can say. From
    // all else, as a card only clicked, it comes to the list anew, which has it go on to its first card.
    const list = centreRef.current && scrollPaneIn(centreRef.current);
    if (!list?.querySelector(":focus-visible")) landOn(centreRef);
  });
  useAppKey("tasks", () => {
    navigate({ name: "tasks" });
    focusSearchOf("tasks");
  });
  useAppKey("notebook", () => {
    navigate({ name: "notebook" });
    focusSearchOf("notebook");
  });
  useAppKey("settings", () => navigate({ name: "settings" }));
  useAppKey("spending", () => navigate({ name: "spending" }));
  useAppKey("page.reload", reload);
  const [isConfigAsked, setConfigAsked] = useState(false);
  // One that Settings was left before is not to come with the next visit.
  if (isConfigAsked && route?.name !== "settings") setConfigAsked(false);
  const configAsk = useMemo<ConfigAsk>(
    () => ({ isAsked: isConfigAsked, take: () => setConfigAsked(false) }),
    [isConfigAsked],
  );
  useAppKey("config.reload", () =>
    flushSync(() => {
      navigate({ name: "settings" });
      setConfigAsked(true);
    }),
  );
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
    StartAgent && (() => openByKey(startHere, compact ? centreRef : goToButton, back)),
  );
  const leaveStart = (go: () => void) => {
    flushSync(() => {
      setStartOpen(false);
      go();
    });
    // Else React Aria gives it back to what opened the dialog.
    landOn(centreRef);
  };
  const readPresets: Starting["onRead"] = (key) => {
    flushSync(() => {
      setReadingFrom(path);
      navigate({ name: "presets", ...(key !== undefined && { show: { of: "preset", key } }) });
    });
    landOn(centreRef);
  };
  const toStartForm =
    readingFrom === undefined
      ? null
      : () => {
          const from = parseRoute(readingFrom);
          setReadingFrom(undefined);
          if (from !== undefined) navigate(from, { going: "back" });
        };
  const openNew = NewProject && (() => setNewOpen(true));
  const leaveNew: Making["onMade"] = (project) => {
    flushSync(() => {
      setNewOpen(false);
      add(project);
    });
    startFirst.current?.focus();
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
  useAppKey("fleet.toggle", compact || !hasRail ? undefined : toggleRail, railOpen);
  useAppKey("details.toggle", hasDetails ? toggleDetails : undefined);

  const backToTerminal = useRef(() => false);
  // At once, as a terminal that is covered can't take the focus it is about to be given.
  const showScreen = () =>
    flushSync(() => {
      setPicked(null);
      uncover();
    });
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

  const isEmpty = useIsEmpty();
  const openCount = useOpenCount() ?? 0;
  const beginning: Beginning = {
    isEmpty,
    startAgent: StartAgent ? startHere : null,
  };
  const screenOf = (shown: Route) => (
    <NewProjectContext value={openNew ?? null}>
      <BeginningContext value={beginning}>
        <StartFormContext value={toStartForm}>
          <ConfigAskContext value={configAsk}>
            {screens[shown.name].centre(shown, size)}
          </ConfigAskContext>
        </StartFormContext>
      </BeginningContext>
    </NewProjectContext>
  );
  const centre = (
    <FrameContext value={ways}>
      {route === undefined ? (
        <PageMessage title="Nothing is at this address.">
          <PageLink to={HOME}>Go to Needs you</PageLink>
        </PageMessage>
      ) : (
        screenOf(route)
      )}
    </FrameContext>
  );
  const details = detailsShown && (
    <Landmark
      as="aside"
      role="complementary"
      label="Details"
      tabIndex={-1}
      className="bz-shell-details right-panel"
      data-full={inRight.isFull || undefined}
      data-over={!inRight.hasRoom || undefined}
      ref={detailsRef}
    >
      {inRight.isBeside && <PanelEdge panel="details" />}
      {!isTab && (
        <div className="bz-shell-details-head">
          <h2 className="bz-shell-details-title">Details</h2>
          <PanelCorner
            panel="Details"
            action="details.toggle"
            size={inRight.resize && { isFull: inRight.isFull, onToggle: inRight.resize }}
            onHide={toggleDetails}
          />
        </div>
      )}
      <div className={DETAILS_PANE}>{detailsBody}</div>
    </Landmark>
  );
  const detailsTab = hasDetails
    ? { isPicked: detailsShown, onPick: inRight.open, panel: details }
    : null;
  const door = hasDetails
    ? { isOpen: detailsSeen, press: toggleDetails, button: detailsButton }
    : null;
  const screenAndDetails =
    detailsOf === undefined ? (
      centre
    ) : (
      <PanelRoom room={room} hasLine={hasDetails} details={details}>
        <DetailsContext value={door}>{centre}</DetailsContext>
      </PanelRoom>
    );
  const shortcuts = (
    <ShortcutList isOpen={keysOpen} onOpenChange={setKeysOpen} side={compact ? "bottom" : "end"} />
  );
  const overlays = (
    <>
      {shortcuts}
      <PageKeys show={showScreen} backRef={backToTerminal} />
      <ProjectKeys
        opensAgent={!compact}
        isSwitching={switcherOpen}
        endSwitching={() => setSwitcherOpen(false)}
      />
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
          onRead={readPresets}
          isAside={readingFrom !== undefined}
          project={startIn}
          asksProject={asksProject}
        />
      )}
      {NewProject && <NewProject isOpen={newOpen} onOpenChange={setNewOpen} onMade={leaveNew} />}
    </>
  );

  const startButton = StartAgent && (
    <Button size="sm" aria-label="Start an agent" {...hintFor("agent.start")} onPress={startHere}>
      + Agent
    </Button>
  );
  /** Whether the welcome is beside the rail, with the way to start the first agent. */
  const isWelcoming =
    isEmpty === true && openCount === 0 && ownTab === "needs-you" && !compact && !railInDrawer;
  const starts = StartAgent && {
    start: startButton,
    startFirst: !isWelcoming && (
      <Button ref={startFirst} variant="primary" {...hintFor("agent.start")} onPress={startHere}>
        Start an agent
      </Button>
    ),
  };

  if (compact) {
    const named = ({ name }: Route) => tabLabel(TAB_ICONS[name], TITLES[name]);
    const kept = ownTab === "screen" ? route : last;
    const lost = route === undefined && tabLabel("circle-alert", "Not found");
    const items = [
      { id: "needs-you", label: tabLabel(TAB_ICONS["needs-you"], "Needs you", <TabCount />) },
      { id: "fleet", label: tabLabel("menu", "Fleet") },
      ...(kept || lost ? [{ id: "screen", label: kept ? named(kept) : lost }] : []),
      { id: "tasks", label: named({ name: "tasks" }) },
      { id: "notebook", label: named(NOTEBOOK) },
    ];
    const openTab = (id: string) => {
      const page = TAB_PAGES[id];
      if (page !== undefined && (ownTab !== id || tab === id)) navigate(page);
      else if (id === "screen" && ownTab !== id && last !== undefined) navigate(last);
      else setPicked(id === "needs-you" || id === "fleet" ? id : null);
    };
    return (
      <div ref={frame} className="bz-shell" data-size={size}>
        <Tabs label="Regions" items={items} selected={tab} onOpen={openTab}>
          {tab === "fleet" ? (
            <Landmark
              as="nav"
              role="navigation"
              label="Rail"
              tabIndex={-1}
              className="bz-shell-rail"
            >
              <div className="bz-shell-rail-ways">
                <ProjectSwitcher isCompact {...switching} onNew={openNew} />
                <SettingsLink />
              </div>
              <RailLists {...(starts && { ways: starts })}>{rail}</RailLists>
            </Landmark>
          ) : (
            <Centre renewal={renewal} landing={centreRef}>
              {tab === "needs-you" ? (
                screenOf(HOME)
              ) : isTab ? (
                <DetailsTabContext value={detailsTab}>{centre}</DetailsTabContext>
              ) : (
                screenAndDetails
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
    openFrom(fleetButton, setKeysOpen);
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
      <RailLists
        ways={{
          ...starts,
          ...(railInDrawer && {
            keys: (
              <Button size="sm" onPress={openKeysFromDrawer}>
                Keys
              </Button>
            ),
          }),
        }}
      >
        {rail}
      </RailLists>
    </Landmark>
  );
  return (
    <div
      ref={frame}
      className="bz-shell"
      data-size={size}
      data-rail={railShown ? undefined : "hidden"}
    >
      <TopBar
        goTo={goToButton}
        keys={keysButton}
        openGoTo={() => openFrom(goToButton, setGoToOpen)}
        openKeys={() => openFrom(keysButton, setKeysOpen)}
        onNewProject={openNew}
        switching={switching}
        fleet={
          hasRail && (
            <PanelButton
              panel="Fleet"
              icon="panel-left"
              action="fleet.toggle"
              isOpen={railShown || railOpen}
              onToggle={toggleRail}
              ref={fleetButton}
            />
          )
        }
      />
      {railInDrawer ? (
        <Sheet side="start" title="Fleet" isOpen={railOpen} onOpenChange={openDrawer}>
          {railRegion}
        </Sheet>
      ) : (
        railShown && railRegion
      )}
      <Centre renewal={renewal} landing={centreRef}>
        {screenAndDetails}
      </Centre>
      {overlays}
    </div>
  );
}
