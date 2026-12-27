import {
  type MouseEvent,
  type PropsWithChildren,
  createContext,
  use,
  useCallback,
  useMemo,
  useSyncExternalStore,
} from "react";
import { parseRoute, pathOf, type Route, type RouteOf, withoutFile } from "./routes.ts";
import { focusOpened, pressesNow } from "./terminal-focus.ts";

/** Calls `listener` whenever the page's path changes: back, forward, or `navigate`. */
function subscribe(listener: () => void): () => void {
  window.addEventListener("popstate", listener);
  return () => window.removeEventListener("popstate", listener);
}

const currentPath = () => window.location.pathname;

/** The page's path, as the address bar shows it. */
export const usePath = (): string => useSyncExternalStore(subscribe, currentPath);

/** The path of the place the page is at: an agent's is the same whichever file is open there. */
function currentPlace(): string {
  const path = currentPath();
  const route = parseRoute(path);
  return route === undefined ? path : pathOf(withoutFile(route));
}

/** How many times `navigate` was asked for the place the page was at already. */
let reopened = 0;

/**
 * Another value after each move of the page to a place, one to where it already is included. Opening
 * a file in an agent's Details and going back from it, by the browser's Back too, is no such move.
 */
export const useMove = (): string =>
  useSyncExternalStore(subscribe, () => `${reopened} ${currentPlace()}`);

/** The route the page's path names, or `undefined` for a path no route takes. */
export function useRoute(): Route | undefined {
  const path = usePath();
  return useMemo(() => parseRoute(path), [path]);
}

/**
 * What a history entry keeps: the path the person was at in the app when they opened it, or, for a
 * file of the notebook they went to from another, when they opened the first.
 */
interface Entry {
  readonly from: string;
}

const isEntry = (state: unknown): state is Entry =>
  typeof state === "object" && state !== null && "from" in state && typeof state.from === "string";

function currentFrom(): string | undefined {
  const state: unknown = window.history.state;
  return isEntry(state) ? state.from : undefined;
}

/**
 * The route the person opened this page from, a reload or a move through history later too, or
 * `undefined` where they came by its address or from a path no route takes.
 */
export function useCameFrom(): Route | undefined {
  const from = useSyncExternalStore(subscribe, currentFrom);
  return useMemo(() => (from === undefined ? undefined : parseRoute(from)), [from]);
}

/** What the entry of `route`, opened from here, keeps. */
function entryFor(route: Route): Entry | null {
  const isOn = route.name === "notebook-file" && parseRoute(currentPath())?.name === route.name;
  const from = isOn ? currentFrom() : currentPath();
  return from === undefined ? null : { from };
}

/**
 * Takes the page to `route` in place, as a new history entry, or in place of the current one with
 * `replace`, and tells every `useRoute`. `pushState` fires no `popstate`, so this does. Unless it
 * replaces, focus goes to the terminal `route` opens, on the page already or not: every way of
 * opening an agent or a shell comes through here. `since` is when the person asked, if not now.
 */
export function navigate(
  route: Route,
  { replace = false, since }: { replace?: boolean; since?: number } = {},
): void {
  const to = pathOf(route);
  const place = currentPlace();
  if (replace) window.history.replaceState(window.history.state, "", to);
  else if (window.location.pathname !== to) window.history.pushState(entryFor(route), "", to);
  if (!replace && currentPlace() === place) reopened += 1;
  window.dispatchEvent(new PopStateEvent("popstate"));
  if (!replace) focusOpened(route, since === undefined ? {} : { since });
}

/**
 * Takes the page to `route`, the agent it is at with another file open or none, as a new history
 * entry. All else stays as it was: what covers the terminal does, and focus isn't taken to it.
 */
export function navigateWithin(route: RouteOf<"agent">): void {
  window.history.pushState(entryFor(route), "", pathOf(route));
  window.dispatchEvent(new PopStateEvent("popstate"));
}

/**
 * `navigate` for an answer that is yet to come: it goes only if the page is still where it was
 * when this was called, so nobody who has gone elsewhere since is taken away from there. Focus goes
 * along only if they have pressed nothing since.
 */
export function navigateFromHere(): (route: Route) => void {
  const from = currentPath();
  const since = pressesNow();
  return (route) => {
    if (currentPath() === from) navigate(route, { since });
  };
}

/**
 * Takes the page to `route` in place of one that has come to nothing, which Back then passes over.
 * Focus goes to the terminal `route` opens.
 */
export function navigateInstead(route: Route): void {
  const from = currentFrom();
  const to = pathOf(route);
  const entry = from === undefined || from === to ? null : ({ from } satisfies Entry);
  window.history.replaceState(entry, "", to);
  window.dispatchEvent(new PopStateEvent("popstate"));
  focusOpened(route);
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
}>;

const LinksContext = createContext<(to: Route) => boolean>(() => false);

/**
 * Has first call on a plain click of each `RouteLink` within: `value` answers whether it took the
 * person to `to` itself, and the page goes there only if it didn't.
 */
export const LinksTaken = LinksContext.Provider;

/** Takes the person to a route as a plain click on a `RouteLink` there does. */
export function useGoTo(): (to: Route) => void {
  const isTaken = use(LinksContext);
  return useCallback(
    (to) => {
      if (!isTaken(to)) navigate(to);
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
        goTo(to);
      }}
    >
      {children}
    </a>
  );
}
