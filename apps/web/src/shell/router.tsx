import {
  type MouseEvent,
  type PropsWithChildren,
  createContext,
  use,
  useCallback,
  useMemo,
  useSyncExternalStore,
} from "react";
import { currentBehind, entryOf, fileStands } from "./history-entry.ts";
import { openFiles } from "./open-files.ts";
import { parseRoute, pathOf, type Route, placeAt, type RouteOf } from "./routes.ts";
import { focusOpened, pressesNow } from "./terminal-focus.ts";
import type { TypeAhead } from "./type-ahead.ts";

/** Calls `listener` whenever the page's path changes: back, forward, or `navigate`. */
function subscribe(listener: () => void): () => void {
  window.addEventListener("popstate", listener);
  return () => window.removeEventListener("popstate", listener);
}

/** Whether the move being told of is the app's own, not a step of the browser's. */
let isOwn = false;

/** Tells the page of a move the app made itself, for which no browser fires an event. */
function tell(): void {
  const was = isOwn;
  isOwn = true;
  window.dispatchEvent(new PopStateEvent("popstate"));
  isOwn = was;
}

const currentPath = () => window.location.pathname;

/** The page's path, as the address bar shows it. */
export const usePath = (): string => useSyncExternalStore(subscribe, currentPath);

const currentPlace = () => placeAt(currentPath());

/** How many times `navigate` was asked for the place the page was at already. */
let reopened = 0;

/** Whether the page came up by itself, in place of one that has come to nothing under the person. */
let isInstead = false;

/**
 * Whether the person made the last move of the page, or loaded it. Where they didn't, they may still
 * be typing for what was there, and those keys must meet nothing they can press.
 */
export const isPersonsMove = (): boolean => !isInstead;

/**
 * Another value after each move of the page to a place, one to where it already is included. Opening
 * a file in an agent's Details and going back from it, by the browser's Back too, is no such move.
 */
export const useMove = (): string =>
  useSyncExternalStore(subscribe, () => `${reopened} ${currentPlace()}`);

/**
 * Puts focus in the terminal of each agent or shell the browser steps to, back or forward, by
 * whatever key or button, as opening it does, until the returned stop. A file open beside an agent's
 * terminal leaves the terminal the focus, and a step within one agent moves none.
 */
export function followSteps(): () => void {
  let place = currentPlace();
  const moved = () => {
    const was = place;
    place = currentPlace();
    if (isOwn) return;
    isInstead = false;
    if (place === was) return;
    const route = parseRoute(currentPath());
    if (route?.name === "agent") focusOpened({ name: "agent", id: route.id });
    if (route?.name === "shell") focusOpened(route);
  };
  window.addEventListener("popstate", moved);
  return () => window.removeEventListener("popstate", moved);
}

/** The route the page's path names, or `undefined` for a path no route takes. */
export function useRoute(): Route | undefined {
  const path = usePath();
  return useMemo(() => parseRoute(path), [path]);
}

const currentFrom = () => currentBehind().at(-1);

/**
 * The route the person opened this page from, a reload or a move through history later too, or
 * `undefined` where they came by its address or from a path no route takes.
 */
export function useCameFrom(): Route | undefined {
  const from = useSyncExternalStore(subscribe, currentFrom);
  return useMemo(() => (from === undefined ? undefined : parseRoute(from)), [from]);
}

/** What the page's history entry keeps as its `name`, where that is words. */
function keptAs(name: "over" | "chart"): string | undefined {
  const state: unknown = window.history.state;
  const kept: unknown = Reflect.get(Object(state), name);
  return typeof kept === "string" ? kept : undefined;
}

/** The path of the picture that is open over the page, as its history entry keeps it. */
export const currentOver = (): string | undefined => keptAs("over");

const currentChart = () => keptAs("chart");

/** Whether a picture or a chart is open over the page, which a step back closes. */
export const isAnyOver = (): boolean => currentOver() !== undefined || currentChart() !== undefined;

/** Whether one is, as it comes and goes. */
export const useIsAnyOver = (): boolean => useSyncExternalStore(subscribe, isAnyOver);

/** The path in the notebook of the picture open over the page, if one is. */
export const useOver = (): string | undefined => useSyncExternalStore(subscribe, currentOver);

/**
 * Opens the picture at `path` of the notebook over the page, as a history entry of the page's own
 * address: one step of the browser's Back closes it, and a reload shows it again.
 */
export const openOver = (path: string): void => openOne({ over: path });

/** The chart of the page that is open over it, by the name it was opened with. */
export const useChartOver = (): string | undefined => useSyncExternalStore(subscribe, currentChart);

/** Opens a chart of the page over it, as `openOver` does a picture; the page finds it by `name`. */
export const openChartOver = (name: string): void => openOne({ chart: name });

/** Forgets the chart that is open over the page, once that has it no more, and stays where it is. */
export function dropChartOver(): void {
  if (currentChart() === undefined) return;
  window.history.replaceState(entryOf(currentBehind()), "", window.location.href);
  tell();
}

function openOne(one: { readonly over: string } | { readonly chart: string }): void {
  const kept = entryOf(currentBehind());
  window.history.pushState({ ...kept, ...one }, "", window.location.href);
  tell();
}

/** Closes what is over the page by the step back that opened it, leaving no entry of it to go back to. */
export function closeOver(): void {
  if (isAnyOver()) window.history.back();
}

/**
 * How a person goes to a page: `on` to it, `into` it by a link in what the page they are at shows,
 * such as a file's own text, or `back`, by its way back.
 */
export type Going = "on" | "into" | "back";

/** Whether both are pages of one set, which a person looks through: going on, none is behind another. */
function isBeside(a: Route, b: Route): boolean {
  if (a.name === "agent") return b.name === "agent" && a.id === b.id;
  return a.name === b.name && (a.name === "presets" || a.name === "notebook-file");
}

/** The paths behind `route` once the person has gone there from here. */
function behindOf(route: Route, going: Going): readonly string[] {
  const behind = currentBehind();
  const to = pathOf(route);
  if (going === "back") {
    const at = behind.lastIndexOf(to);
    return at < 0 ? behind : behind.slice(0, at);
  }
  const here = parseRoute(currentPath());
  const others = behind.filter((path) => path !== to);
  // `/` is a page by another path.
  if (here === undefined || pathOf(here) === to) return others;
  if (going === "into" || !isBeside(here, route)) return [...others, pathOf(here)];
  const last = others.findLastIndex((path) => {
    const at = parseRoute(path);
    return at === undefined || !isBeside(at, route);
  });
  return others.slice(0, last + 1);
}

/** Whether a file waits to be open again in the Details of the agent `route` names alone. */
const hasWaiting = (route: Route) =>
  route.name === "agent" && route.file === undefined && openFiles.of(route.id) !== undefined;

/** What an entry of `route` with `behind` behind it keeps, a file that waits there included. */
const entryAt = (route: Route, behind: readonly string[]) =>
  entryOf(behind, hasWaiting(route) ? "waits" : undefined);

/** Puts `route` in place of the page, with the same behind it but itself. */
function replaceWith(route: Route): void {
  const to = pathOf(route);
  const behind = currentBehind().filter((path) => path !== to);
  window.history.replaceState(entryAt(route, behind), "", to);
}

/** Whether the page is at the agent `route` names alone, with a file open in its Details. */
function isWithFile(route: Route): boolean {
  if (route.name !== "agent" || route.file !== undefined) return false;
  const here = parseRoute(currentPath());
  return here?.name === "agent" && here.id === route.id && here.file !== undefined;
}

/**
 * Takes the page to `route` in place, as a new history entry, or in place of the current one with
 * `replace`, and tells every `useRoute`. `pushState` fires no `popstate`, so this does. Unless it
 * replaces, focus goes to the terminal `route` opens, on the page already or not: every way of
 * opening an agent or a shell comes through here. `since` is when the person asked, if not now.
 *
 * An agent named alone is come to with the file last open in its Details, which stays open where the
 * page is there already: only going back within them closes it (`navigateWithin`).
 */
export function navigate(
  route: Route,
  {
    replace = false,
    going = "on",
    since,
  }: { replace?: boolean; going?: Going; since?: number } = {},
): void {
  const to = pathOf(route);
  const place = currentPlace();
  if (replace) replaceWith(route);
  else if (window.location.pathname !== to && (going === "back" || !isWithFile(route))) {
    window.history.pushState(entryAt(route, behindOf(route, going)), "", to);
  }
  if (!replace) isInstead = false;
  if (!replace && currentPlace() === place) reopened += 1;
  tell();
  if (!replace) focusOpened(route, since === undefined ? {} : { since });
}

/**
 * Takes the page to `route`, the agent it is at with another file open or none, as a new history
 * entry. All else stays as it was: what covers the terminal does, and focus isn't taken to it.
 */
export function navigateWithin(route: RouteOf<"agent">, going: Going = "on"): void {
  window.history.pushState(entryOf(behindOf(route, going)), "", pathOf(route));
  tell();
}

const isRecalled = () => fileStands("recalled");

/** Whether the file open in the agent's Details is there because it was the last time. */
export const useRecalled = (): boolean => useSyncExternalStore(subscribe, isRecalled);

/**
 * Opens the file last open in the Details of the agent the page is at, in place of the agent's own
 * entry, with the files that led to it behind it again; nothing where none was.
 */
export function recallFile(id: string): void {
  const { file, openers = [] } = openFiles.of(id) ?? {};
  if (file === undefined) return;
  const to = pathOf({ name: "agent", id, file });
  const others = currentBehind().filter((path) => path !== to && !openers.includes(path));
  window.history.replaceState(entryOf([...others, ...openers], "recalled"), "", to);
  tell();
}

/**
 * Leaves the file open in the agent's Details for the agent's own address as they are hidden. It
 * waits there to be open again once they are seen. One that was recalled leaves no entry of its own,
 * so that hiding and showing them doesn't fill the history.
 */
export function hideFile(id: string): void {
  const agent: Route = { name: "agent", id };
  const entry = entryAt(agent, behindOf(agent, "on"));
  if (isRecalled()) window.history.replaceState(entry, "", pathOf(agent));
  else window.history.pushState(entry, "", pathOf(agent));
  tell();
}

/** Has the agent's own Details in place of a recalled file that is no longer there, and forgets it. */
export function dropFile(id: string): void {
  const agent: Route = { name: "agent", id };
  window.history.replaceState(entryOf(behindOf(agent, "on")), "", pathOf(agent));
  tell();
}

/**
 * `navigate` for an answer that is yet to come: it goes only if the page is still where it was
 * when this was called, so nobody who has gone elsewhere since is taken away from there. Focus goes
 * along only if they have pressed nothing since. `typed` is what they type meanwhile for the shell
 * the answer gives.
 */
export function navigateFromHere(typed?: TypeAhead): (route: Route) => void {
  const from = currentPath();
  const since = pressesNow();
  return (route) => {
    if (currentPath() !== from) return typed?.stop();
    if (route.name === "shell") typed?.for(route.id);
    navigate(route, { since });
  };
}

/**
 * Takes the page to `route` in place of one that has come to nothing, which Back then passes over.
 * Focus goes to the terminal `route` opens.
 */
export function navigateInstead(route: Route): void {
  isInstead = true;
  replaceWith(route);
  tell();
  // Nothing typed is kept for it: that was meant for the one that is gone.
  focusOpened(route, { since: pressesNow() });
}

/** A click the page should take in place: the main button, with no key that opens elsewhere. */
const inPlace = (e: MouseEvent) =>
  e.button === 0 && !e.defaultPrevented && !e.metaKey && !e.ctrlKey && !e.shiftKey && !e.altKey;

export type RouteLinkProps = PropsWithChildren<{
  to: Route;
  className?: string;
  /** What it is read out as, where its text isn't enough; it starts with that text. */
  label?: string;
  /** The id of the element that says more of it, as a button's key hint does. */
  describedBy?: string | undefined;
  /** The page is of what it leads to, though not that page itself. */
  isWithin?: boolean;
  going?: Going;
}>;

const LinksContext = createContext<(to: Route, going: Going) => boolean>(() => false);

/**
 * Has first call on a plain click of each `RouteLink` within: `value` answers whether it took the
 * person to `to` itself, and the page goes there only if it didn't.
 */
export const LinksTaken = LinksContext.Provider;

/** Who has first call on the links around here, for what takes some of them and leaves it the rest. */
export const useLinksTaken = () => use(LinksContext);

/** Takes the person to a route as a plain click on a `RouteLink` there does. */
export function useGoTo(): (to: Route, going?: Going) => void {
  const isTaken = use(LinksContext);
  return useCallback(
    (to, going = "on") => {
      if (!isTaken(to, going)) navigate(to, { going });
    },
    [isTaken],
  );
}

/**
 * A link to `to`: a real `href`, so it opens in a new tab or window as any link does, and a plain
 * click goes there in place. It is marked the current page while the page is there.
 */
export function RouteLink({
  to,
  className,
  label,
  describedBy,
  isWithin = false,
  going,
  children,
}: RouteLinkProps) {
  const href = pathOf(to);
  const isHere = usePath() === href;
  const goTo = useGoTo();
  return (
    <a
      href={href}
      className={className}
      aria-label={label}
      aria-describedby={describedBy}
      aria-current={isHere ? "page" : isWithin || undefined}
      onClick={(e) => {
        if (!inPlace(e)) return;
        e.preventDefault();
        goTo(to, going);
      }}
    >
      {children}
    </a>
  );
}
