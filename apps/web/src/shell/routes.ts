/**
 * The app's routes, on path URLs (docs/app-architecture.md §7): one table, each route parsed from
 * a path and built back into one. A screen names where to go by a `Route`, never by a string.
 */
export type Route =
  | { readonly name: "needs-you" }
  | { readonly name: "agent"; readonly id: string }
  | { readonly name: "shell"; readonly id: string }
  | { readonly name: "tasks" }
  /** The task's page, or that page `at` its files. */
  | { readonly name: "task"; readonly id: string; readonly at?: "files" }
  /** Where a file in the task's folder had its page, by its path there: it leads to the notebook's. */
  | { readonly name: "task-file"; readonly id: string; readonly path: string }
  /** Every folder of the notebook. */
  | { readonly name: "notebook" }
  /** A file of the notebook, by its whole path there. */
  | { readonly name: "notebook-file"; readonly path: string }
  | { readonly name: "settings" };

export type RouteName = Route["name"];

/** The route of `name`, with the params it takes. */
export type RouteOf<N extends RouteName> = Extract<Route, { readonly name: N }>;

/** The page of the task `id`, at its short id where it has one. */
export const taskRoute = (id: string, shortId: string | null): Route => ({
  name: "task",
  id: shortId ?? id,
});

/** Where `/` goes: the first screen, and the one notifications open. */
export const HOME: Route = { name: "needs-you" };

/** Each route without params, by its one segment. */
const FIXED: Readonly<Record<string, Route>> = {
  "needs-you": { name: "needs-you" },
  tasks: { name: "tasks" },
  notebook: { name: "notebook" },
  settings: { name: "settings" },
};

/** Each route of one id, by the segment before it. */
const BY_ID = {
  agents: (id: string): Route => ({ name: "agent", id }),
  shells: (id: string): Route => ({ name: "shell", id }),
  tasks: (id: string): Route => ({ name: "task", id }),
} as const;

const isById = (segment: string): segment is keyof typeof BY_ID => Object.hasOwn(BY_ID, segment);

/** A path segment as written, or `undefined` for one no browser would send whole. */
function decoded(segment: string): string | undefined {
  try {
    return decodeURIComponent(segment);
  } catch {
    return undefined;
  }
}

/** Ids no route takes: empty, or a dot segment, which a URL built on the id would resolve away. */
const NOT_IDS: ReadonlySet<string> = new Set(["", ".", ".."]);

/**
 * The route `path` names, `HOME` for `/`, or `undefined` for a path no route takes. One trailing
 * slash is ignored. Fixed segments are matched as sent; an id is decoded, and is never empty, `.`
 * or `..`.
 */
export function parseRoute(path: string): Route | undefined {
  if (path === "/") return HOME;
  const [, first = "", second, ...rest] = (path.endsWith("/") ? path.slice(0, -1) : path).split(
    "/",
  );
  if (first === "tasks" && second !== undefined && rest[0] === "files") {
    return taskFile(second, rest.slice(1));
  }
  if (first === "notebook" && second !== undefined) {
    const below = pathBelow([second, ...rest]);
    return below === undefined ? undefined : { name: "notebook-file", path: below };
  }
  if (rest.length > 0) return undefined;
  if (second === undefined) return Object.hasOwn(FIXED, first) ? FIXED[first] : undefined;
  const id = decoded(second);
  if (!isById(first) || id === undefined || NOT_IDS.has(id)) return undefined;
  return BY_ID[first](id);
}

/** The file that `parts`, each as sent, name below the task sent as `task`; its files for none. */
function taskFile(task: string, parts: readonly string[]): Route | undefined {
  const id = decoded(task);
  if (id === undefined || NOT_IDS.has(id)) return undefined;
  if (parts.length === 0) return { name: "task", id, at: "files" };
  const path = pathBelow(parts);
  return path === undefined ? undefined : { name: "task-file", id, path };
}

/** The path that `parts`, each as sent, name below a folder, if each names something in it. */
function pathBelow(parts: readonly string[]): string | undefined {
  const names = parts.map(decoded);
  return names.some((name) => name === undefined || NOT_IDS.has(name) || name.includes("/"))
    ? undefined
    : names.join("/");
}

const escaped = (path: string) => path.split("/").map(encodeURIComponent).join("/");

/** The path each route's own segment, or the one before its id, starts with. */
const BASE: Readonly<Record<RouteName, string>> = {
  "needs-you": "/needs-you",
  agent: "/agents",
  shell: "/shells",
  tasks: "/tasks",
  task: "/tasks",
  "task-file": "/tasks",
  notebook: "/notebook",
  "notebook-file": "/notebook",
  settings: "/settings",
};

/** The path of `route`, which `parseRoute` reads back as the same route. */
export function pathOf(route: Route): string {
  if (route.name === "notebook-file") return `${BASE[route.name]}/${escaped(route.path)}`;
  if (!("id" in route)) return BASE[route.name];
  const own = `${BASE[route.name]}/${encodeURIComponent(route.id)}`;
  if (route.name === "task" && route.at !== undefined) return `${own}/${route.at}`;
  if (route.name !== "task-file") return own;
  return `${own}/files/${escaped(route.path)}`;
}
