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
 * What a history entry keeps: the paths behind its page, which its way back and those after it lead
 * through. Its own is never among them, and none is twice, so ways back always come to an end.
 */
interface Entry {
  /** The last of them, where its way back leads. */
  readonly from: string;
  /** Those before it, the last one last; an entry of a page loaded before they were kept has none. */
  readonly before?: readonly string[];
}

/** The most paths an entry keeps. */
const MOST_BEHIND = 20;

const isEntry = (state: unknown): state is Entry =>
  typeof state === "object" && state !== null && "from" in state && typeof state.from === "string";

const isPath = (path: unknown): path is string => typeof path === "string";

/** The paths behind the page, the last one last. */
function currentBehind(): readonly string[] {
  const state: unknown = window.history.state;
  if (!isEntry(state)) return [];
  const before: unknown = state.before;
  return [...(Array.isArray(before) ? before.filter(isPath) : []), state.from];
}

const currentFrom = () => currentBehind().at(-1);

/** What an entry with `behind` behind its page keeps. */
function entryOf(behind: readonly string[]): Entry | null {
  const from = behind.at(-1);
  if (from === undefined) return null;
  const before = behind.slice(-MOST_BEHIND, -1);
  return before.length === 0 ? { from } : { from, before };
}

/**
 * The route the person opened this page from, a reload or a move through history later too, or
 * `undefined` where they came by its address or from a path no route takes.
 */
export function useCameFrom(): Route | undefined {
  const from = useSyncExternalStore(subscribe, currentFrom);
  return useMemo(() => (from === undefined ? undefined : parseRoute(from)), [from]);
}

/** The path of the picture that is open over the page, as its history entry keeps it. */
export function currentOver(): string | undefined {
  const state: unknown = window.history.state;
  if (typeof state !== "object" || state === null || !("over" in state)) return undefined;
  return typeof state.over === "string" ? state.over : undefined;
}

/** The path in the notebook of the picture open over the page, if one is. */
export const useOver = (): string | undefined => useSyncExternalStore(subscribe, currentOver);

/**
 * Opens the picture at `path` of the notebook over the page, as a history entry of the page's own
 * address: one step of the browser's Back closes it, and a reload shows it again.
 */
export function openOver(path: string): void {
  const kept = entryOf(currentBehind());
  window.history.pushState({ ...kept, over: path }, "", window.location.href);
  window.dispatchEvent(new PopStateEvent("popstate"));
}

/** Closes the picture over the page by the step back that opened it, leaving no entry of it to go back to. */
export function closeOver(): void {
  if (currentOver() !== undefined) window.history.back();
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

/** Puts `to` in place of the page, with the same behind it but itself. */
function replacePath(to: string): void {
  const behind = currentBehind().filter((path) => path !== to);
  window.history.replaceState(entryOf(behind), "", to);
}

/**
 * Takes the page to `route` in place, as a new history entry, or in place of the current one with
 * `replace`, and tells every `useRoute`. `pushState` fires no `popstate`, so this does. Unless it
 * replaces, focus goes to the terminal `route` opens, on the page already or not: every way of
 * opening an agent or a shell comes through here. `since` is when the person asked, if not now.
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
  if (replace) replacePath(to);
  else if (window.location.pathname !== to) {
    window.history.pushState(entryOf(behindOf(route, going)), "", to);
  }
  if (!replace && currentPlace() === place) reopened += 1;
  window.dispatchEvent(new PopStateEvent("popstate"));
  if (!replace) focusOpened(route, since === undefined ? {} : { since });
}

/**
 * Takes the page to `route`, the agent it is at with another file open or none, as a new history
 * entry. All else stays as it was: what covers the terminal does, and focus isn't taken to it.
 */
export function navigateWithin(route: RouteOf<"agent">, going: Going = "on"): void {
  window.history.pushState(entryOf(behindOf(route, going)), "", pathOf(route));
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
  replacePath(pathOf(route));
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
