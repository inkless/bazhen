import { type MouseEvent, type PropsWithChildren, useMemo, useSyncExternalStore } from "react";
import { parseRoute, pathOf, type Route } from "./routes.ts";

/** Calls `listener` whenever the page's path changes: back, forward, or `navigate`. */
function subscribe(listener: () => void): () => void {
  window.addEventListener("popstate", listener);
  return () => window.removeEventListener("popstate", listener);
}

const currentPath = () => window.location.pathname;

/** The page's path, as the address bar shows it. */
export const usePath = (): string => useSyncExternalStore(subscribe, currentPath);

/** The route the page's path names, or `undefined` for a path no route takes. */
export function useRoute(): Route | undefined {
  const path = usePath();
  return useMemo(() => parseRoute(path), [path]);
}

/**
 * Takes the page to `route` in place, as a new history entry, or in place of the current one with
 * `replace`, and tells every `useRoute`. `pushState` fires no `popstate`, so this does.
 */
export function navigate(route: Route, { replace = false }: { replace?: boolean } = {}): void {
  const to = pathOf(route);
  if (replace) window.history.replaceState(null, "", to);
  else if (window.location.pathname !== to) window.history.pushState(null, "", to);
  else return;
  window.dispatchEvent(new PopStateEvent("popstate"));
}

/**
 * `navigate` for an answer that is yet to come: it goes only if the page is still where it was
 * when this was called, so nobody who has gone elsewhere since is taken away from there.
 */
export function navigateFromHere(): (route: Route) => void {
  const from = currentPath();
  return (route) => {
    if (currentPath() === from) navigate(route);
  };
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
}>;

/**
 * A link to `to`: a real `href`, so it opens in a new tab or window as any link does, and a plain
 * click goes there in place. It is marked the current page while the page is there.
 */
export function RouteLink({ to, className, label, describedBy, children }: RouteLinkProps) {
  const href = pathOf(to);
  const here = usePath() === href;
  return (
    <a
      href={href}
      className={className}
      aria-label={label}
      aria-describedby={describedBy}
      aria-current={here ? "page" : undefined}
      onClick={(e) => {
        if (!inPlace(e)) return;
        e.preventDefault();
        navigate(to);
      }}
    >
      {children}
    </a>
  );
}
