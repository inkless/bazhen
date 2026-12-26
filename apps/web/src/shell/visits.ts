import { type Route, parseRoute, pathOf } from "./routes.ts";

/** The agents and shells the person has been at in this page, the latest last. */
let visited: readonly Route[] = [];

function visit() {
  const route = parseRoute(window.location.pathname);
  if (route?.name !== "agent" && route?.name !== "shell") return;
  const path = pathOf(route);
  visited = [...visited.filter((one) => pathOf(one) !== path), route];
}

/** Follows where the person goes, until the returned stop. */
export function followVisits(): () => void {
  visit();
  window.addEventListener("popstate", visit);
  return () => {
    window.removeEventListener("popstate", visit);
    visited = [];
  };
}

/** The agents and shells the person has been at, the latest first, a reload forgetting them. */
export const visits = (): readonly Route[] => visited.toReversed();
