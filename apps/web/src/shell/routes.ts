/**
 * The app's routes, on path URLs (docs/app-architecture.md §7): one table, each route parsed from
 * a path and built back into one. A screen names where to go by a `Route`, never by a string.
 */
export type Route =
  | { readonly name: "needs-you" }
  /** The agent's page, with a file open in its Details where one is named, by its whole path in the notebook. */
  | { readonly name: "agent"; readonly id: string; readonly file?: string }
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
  /** A folder of the notebook, by its whole path there. */
  | { readonly name: "notebook-folder"; readonly path: string }
  /** The settings, or that page `at` its plugins. */
  | { readonly name: "settings"; readonly at?: "plugins" }
  /** What agents spent, by day, project and agent. */
  | { readonly name: "spending" }
  /** What agents start with, at one of its pages, or its list. */
  | { readonly name: "presets"; readonly show?: StartsPage };

/** A page of what agents start with: one preset's text, or what every preset's agent gets. */
export type StartsPage =
  | { readonly of: "preset"; readonly key: string }
  | { readonly of: "text" }
  /** What a Minimal agent, one of no preset, gets in place of them all. */
  | { readonly of: "plain" }
  /** The person's own words for every agent. */
  | { readonly of: "own" }
  | { readonly of: "reminders" }
  | { readonly of: "tools"; readonly harness: string }
  /** One of the person's skills. */
  | { readonly of: "skill"; readonly name: string }
  /** The text one agent was given at its launch. */
  | { readonly of: "agent"; readonly id: string };

export type RouteName = Route["name"];

/** The route of `name`, with the params it takes. */
export type RouteOf<N extends RouteName> = Extract<Route, { readonly name: N }>;

/** The page of the task `id`, at its short id where it has one. */
export const taskRoute = (id: string, shortId: string | null): Route => ({
  name: "task",
  id: shortId ?? id,
});

/** `route`, less the file open there: what is shown beside a terminal is no place of its own. */
export const withoutFile = (route: Route): Route =>
  route.name === "agent" ? { name: "agent", id: route.id } : route;

/** Where `/` goes: the first screen, and the one notifications open. */
export const HOME: Route = { name: "needs-you" };

/** Each route without params, by its one segment. */
const FIXED: Readonly<Record<string, Route>> = {
  "needs-you": { name: "needs-you" },
  tasks: { name: "tasks" },
  notebook: { name: "notebook" },
  settings: { name: "settings" },
  spending: { name: "spending" },
  presets: { name: "presets" },
};

/** Each route of one id, by the segment before it. */
const BY_ID = {
  agents: (id: string): Route => ({ name: "agent", id }),
  shells: (id: string): Route => ({ name: "shell", id }),
  tasks: (id: string): Route => ({ name: "task", id }),
  presets: (key: string): Route => ({ name: "presets", show: { of: "preset", key } }),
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
 * slash is ignored, but below the notebook, where it tells a folder from a file. Fixed segments are matched as sent; an id is decoded, and is never empty, `.`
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
    if (below === undefined) return undefined;
    return { name: path.endsWith("/") ? "notebook-folder" : "notebook-file", path: below };
  }
  if (first === "agents" && second !== undefined && rest.length === 1 && rest[0] === "told") {
    const id = decoded(second);
    if (id === undefined || NOT_IDS.has(id)) return undefined;
    return { name: "presets", show: { of: "agent", id } };
  }
  if (first === "agents" && second !== undefined && rest[0] === "files" && rest.length > 1) {
    const id = decoded(second);
    const file = pathBelow(rest.slice(1));
    return id === undefined || NOT_IDS.has(id) || file === undefined
      ? undefined
      : { name: "agent", id, file };
  }
  if (first === "settings" && second === "plugins" && rest.length === 0) {
    return { name: "settings", at: "plugins" };
  }
  if (first === "presets" && second !== undefined && rest.length > 0) {
    return startsPage(second, rest);
  }
  if (rest.length > 0) return undefined;
  if (second === undefined) return Object.hasOwn(FIXED, first) ? FIXED[first] : undefined;
  const id = decoded(second);
  if (!isById(first) || id === undefined || NOT_IDS.has(id)) return undefined;
  return BY_ID[first](id);
}

/** The pages below `/presets/all`. */
const FOR_ALL = ["text", "plain", "own", "reminders"] as const;

/** The page below `/presets` that isn't a preset's own: two segments, so no preset's key is one. */
function startsPage(group: string, [page = "", ...rest]: readonly string[]): Route | undefined {
  if (rest.length > 0) return undefined;
  const forAll = FOR_ALL.find((of) => of === page);
  if (group === "all" && forAll !== undefined) {
    return { name: "presets", show: { of: forAll } };
  }
  const id = decoded(page);
  if (id === undefined || NOT_IDS.has(id)) return undefined;
  if (group === "skills") return { name: "presets", show: { of: "skill", name: id } };
  return group === "tools" ? { name: "presets", show: { of: "tools", harness: id } } : undefined;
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
  "notebook-folder": "/notebook",
  settings: "/settings",
  spending: "/spending",
  presets: "/presets",
};

/** The path of a page of what agents start with, below its list's. */
function startsPath(show: Exclude<StartsPage, { of: "agent" }>): string {
  if (show.of === "preset") return encodeURIComponent(show.key);
  if (show.of === "skill") return `skills/${encodeURIComponent(show.name)}`;
  return show.of === "tools" ? `tools/${encodeURIComponent(show.harness)}` : `all/${show.of}`;
}

/** The path of `route`, which `parseRoute` reads back as the same route. */
export function pathOf(route: Route): string {
  if (route.name === "notebook-file") return `${BASE[route.name]}/${escaped(route.path)}`;
  if (route.name === "notebook-folder") return `${BASE[route.name]}/${escaped(route.path)}/`;
  if (route.name === "presets" && route.show !== undefined) {
    if (route.show.of === "agent") {
      return `${BASE.agent}/${encodeURIComponent(route.show.id)}/told`;
    }
    return `${BASE.presets}/${startsPath(route.show)}`;
  }
  if (route.name === "settings" && route.at !== undefined) return `${BASE.settings}/${route.at}`;
  if (!("id" in route)) return BASE[route.name];
  const own = `${BASE[route.name]}/${encodeURIComponent(route.id)}`;
  if (route.name === "task" && route.at !== undefined) return `${own}/${route.at}`;
  if (route.name === "agent" && route.file !== undefined) {
    return `${own}/files/${escaped(route.file)}`;
  }
  if (route.name !== "task-file") return own;
  return `${own}/files/${escaped(route.path)}`;
}

/** The path of the place `path` is at: an agent's is the same whichever file is open there. */
export function placeAt(path: string): string {
  const route = parseRoute(path);
  return route === undefined ? path : pathOf(withoutFile(route));
}
