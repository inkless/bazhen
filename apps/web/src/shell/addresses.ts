import { createContext } from "react";
import { type Route, parseRoute } from "./routes.ts";

/** Where Bazhen is, as this page knows it. */
export interface Here {
  /** The page's own origin, by whatever name or tunnel it was opened. */
  readonly origin: string;
  /** The address the daemon serves the app at on its own computer, once it has said. */
  readonly served: string | null;
}

/** Where a whole address leads: to a page of this Bazhen, or out of the app. */
export type Destination =
  | { readonly address: string; readonly route: Route }
  | { readonly address: string; readonly outside: string };

/** The longest address that leads anywhere, in characters. */
const LONGEST = 2048;
/**
 * Where the daemon serves the notebook's files as they are. A link there opens the file's page
 * instead: a tab of its own shows no pass, so from elsewhere it would be refused.
 */
const FILES = "/v1/files/";
/** A computer's names for itself, under which its agents print the same address. */
const ITSELF: ReadonlySet<string> = new Set(["127.0.0.1", "localhost", "[::1]"]);

/** Whether `url` is at `origin`, or would be under another name of the computer it is on. */
function isAt(url: URL, origin: string): boolean {
  const at = URL.parse(origin);
  if (at === null) return false;
  if (url.origin === at.origin) return true;
  return (
    ITSELF.has(url.hostname) &&
    ITSELF.has(at.hostname) &&
    url.protocol === at.protocol &&
    url.port === at.port
  );
}

/**
 * Where `address` leads, whoever wrote it, or null for one the app doesn't open: any that isn't http
 * or https, one with a user's name in it, which can pass for another site's, and one of this
 * Bazhen's that is neither a page nor a file, which the desktop app would open in the app's place.
 */
export function destinationOf(address: string, { origin, served }: Here): Destination | null {
  const url = address.length > LONGEST ? null : URL.parse(address);
  if (url === null || (url.protocol !== "http:" && url.protocol !== "https:")) return null;
  if (url.username !== "" || url.password !== "") return null;
  if (!isAt(url, origin) && !(served !== null && isAt(url, served))) {
    return { address: url.href, outside: url.href };
  }
  if (url.pathname.startsWith(FILES)) {
    return leadingTo(url, `/notebook/${url.pathname.slice(FILES.length)}`);
  }
  return leadingTo(url, url.pathname);
}

/** The app's page at `path`, which is where `url` leads; null where there is none. */
function leadingTo(url: URL, path: string): Destination | null {
  const route = parseRoute(path);
  return route === undefined ? null : { address: url.href, route };
}

/** The file or the task whose page `route` is, as a person would search for it. */
function namedBy(route: Route): string | undefined {
  if (route.name === "notebook-file") return route.path;
  if (route.name === "task-file") return `${route.id}/${route.path}`;
  if (route.name === "agent") return route.file;
  return route.name === "task" ? route.id : undefined;
}

/**
 * What a link to the file or the task whose page `route` is says of it: a file by its folder and its
 * name, as `LK-1/design.html`. Undefined for any other page.
 */
export const shortName = (route: Route): string | undefined =>
  namedBy(route)?.split("/").slice(-2).join("/");

/**
 * What to look for when `typed` is searched: the file or the task whose page's address it is, as
 * `leadsTo` reads one, or else what was typed.
 */
export function soughtBy(typed: string, leadsTo: (address: string) => Destination | null): string {
  const to = leadsTo(typed.trim());
  return (to !== null && "route" in to ? namedBy(to.route) : undefined) ?? typed;
}

/** `destinationOf` for the page as it stands. */
export const DestinationContext = createContext((address: string): Destination | null =>
  destinationOf(address, { origin: window.location.origin, served: null }),
);
