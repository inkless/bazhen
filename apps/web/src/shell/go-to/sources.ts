import type { AppKey } from "@bazhen/protocol/web";
import type { PaletteGroup, PaletteItem } from "@bazhen/web-ui/CommandPalette.tsx";
import type { PaletteScope } from "@bazhen/web-ui/palette-scope.ts";
import {
  ALL_ACTION,
  APP_KEY_TABLE,
  type AppAction,
  chordFor,
  isProjectAction,
} from "../keys/table.ts";
import { saidAgent } from "../../subjects/agent-name.tsx";
import type { NamesFound, NamesSought } from "../../subjects/names.ts";
import { bare, foundByName, wordedBy } from "../../subjects/place.ts";
import { placeOfName, type SearchName } from "../../subjects/search.ts";
import { placeOf } from "../../subjects/task-files.ts";
import { type NamedTask, taskName } from "../../subjects/tasks.ts";
import { type Route, taskRoute } from "../routes.ts";

/** An agent as Go to finds it: the fields of the agents view's row it reads. */
export interface GoToAgent {
  readonly id: string;
  readonly label: string;
  readonly name: string;
  readonly project: string | null;
  readonly headline: { readonly text: string } | null;
}

/** A task as Go to finds it: the fields of the tasks view's rows it reads. */
export interface GoToTask extends NamedTask {
  readonly id: string;
}

/** A shell as Go to finds it: the fields of the shells view's row it reads. */
export interface GoToShell {
  readonly id: string;
  readonly label: string;
  readonly cwd: string;
  /** The agent it was opened for, or null for a standalone shell. */
  readonly linkedAgentId: string | null;
  readonly state: string;
}

/** A project as Go to finds it: the fields of the switcher's row it reads. */
export interface GoToProject {
  readonly id: string;
  readonly name: string;
  readonly agents: readonly unknown[];
}

/** What Go to searches. */
export interface GoToSources {
  /** In the fleet's order. */
  readonly agents: readonly GoToAgent[];
  readonly tasks: readonly GoToTask[];
  readonly shells: readonly GoToShell[];
  /** What the daemon found by its name last; null for nothing asked yet. */
  readonly names: NamesFound | null;
  /** Those the project switcher offers, in its order. */
  readonly projects: readonly GoToProject[];
  /** The actions the app can do now, as their keys would: the others aren't listed. */
  readonly actions: ReadonlySet<AppAction>;
  /** The keys the actions have now. */
  readonly bindings: readonly AppKey[];
}

/** Go to's scopes, in the order its placeholder names them. */
export const GO_TO_SCOPES: readonly PaletteScope[] = [
  { key: "actions", char: ">", word: "action", name: "Actions", what: "Actions and commands" },
  { key: "agents", char: "@", word: "agent", name: "Agents", what: "Agents in every project" },
  {
    key: "tasks",
    char: "#",
    word: "task",
    name: "Tasks",
    what: "Every task, the open ones first",
  },
  { key: "projects", char: "!", word: "project", name: "Projects", what: "Projects" },
  { key: "shells", char: "$", word: "shell", name: "Shells", what: "Shells, yours and agents'" },
  {
    key: "files",
    char: "/",
    word: "file",
    name: "Files",
    what: "Files and folders in the notebook",
  },
];

/** How many actions show before the agents while nothing is typed. */
const FIRST_ACTIONS = 6;

/** How many tasks show among other finds, and in their own scope. */
const TASKS_AMONG = 5;
const TASKS_SCOPED = 30;

/** How many of the names the daemon found show below other finds, and in a scope. */
const NAMES_AMONG = 8;
const NAMES_SCOPED = 30;

/** Shells that can't be gone to: lost with their holder, or closed. */
const GONE: ReadonlySet<string> = new Set(["lost", "closed"]);

const holds = (query: string) => {
  const wanted = query.trim().toLowerCase();
  return (...texts: readonly (string | null | undefined)[]) =>
    texts.some((text) => text?.toLowerCase().includes(wanted) === true);
};

/** Those of `items` that `first` holds for, then those the next one does, and so on, each once. */
const inTurn = <T>(items: readonly T[], ...first: readonly ((item: T) => boolean)[]): T[] => [
  ...new Set(first.flatMap((isIt) => items.filter(isIt))),
];

/** Those `isFirst` holds for before the rest, each in the order they came. */
const firstOf = <T>(items: readonly T[], isFirst: (item: T) => boolean): T[] => [
  ...items.filter(isFirst),
  ...items.filter((item) => !isFirst(item)),
];

/** The agents found by their name, and then those found by their project or headline. */
function agentItems(sources: GoToSources, query: string): PaletteItem[] {
  const found = foundByName(
    sources.agents,
    query,
    ({ name }) => name,
    ({ label, project, headline }) => [label, project, headline?.text],
  );
  return found.map(({ id, label, project, headline }) => {
    const detail = [project, headline?.text].filter((part) => part != null).join(" · ");
    const said = { label: saidAgent(label) };
    return { id: `agent:${id}`, label, said, ...(detail !== "" && { detail }) };
  });
}

/** Whether a short id is all that was typed, with its dash, a space or neither. */
const isTypedId = (query: string) => {
  const typed = bare(query);
  return (shortId: string | null) => shortId !== null && bare(shortId) === typed;
};

/**
 * The tasks found, the one whose short id is all that was typed first: Enter opens the first. Those
 * found only by the start of a short id typed without its dash come after those that have what is typed
 * as it stands, and those that have only its words come last.
 */
function taskItems(sources: GoToSources, query: string): PaletteItem[] {
  const hit = holds(query);
  const typed = isTypedId(query);
  const isWorded = wordedBy(query);
  const start = bare(query);
  const found = inTurn(
    sources.tasks,
    (task) => hit(taskName(task)),
    ({ shortId }) => shortId !== null && bare(shortId).startsWith(start),
    (task) => isWorded(taskName(task)),
  );
  return firstOf(found, ({ shortId }) => typed(shortId)).map(({ id, shortId, title }) => ({
    id: `task:${shortId ?? id}`,
    label: shortId ?? title,
    ...(shortId !== null && { detail: title }),
  }));
}

/** What a name of the notebook is called in a row's first column. */
const KIND = { task: "Task", folder: "Folder", file: "File" } as const;

/** The row of what is called so, and under which name of it `targetOf` goes there. */
function nameItem(name: SearchName): PaletteItem {
  const { of, task, file, alike } = name;
  const kind = KIND[of];
  if (of === "task" && task !== null) {
    const { id, shortId, title } = task;
    return {
      id: `task:${shortId ?? id}`,
      kind,
      label: shortId ?? title,
      ...(shortId !== null && { detail: title }),
    };
  }
  const details = [
    placeOfName(name),
    task?.shortId && task.title,
    alike > 0 && `${alike.toLocaleString("en")} more are called so`,
  ];
  return {
    id: file === null ? `folder:${name.path}` : `file:${placeOf(file)}`,
    kind,
    label: name.name,
    detail: details.filter(Boolean).join(" · "),
  };
}

/** What the daemon is asked for by its name for `query` in `scope`; null for nothing. */
export function namesSought(query: string, scope: PaletteScope | undefined): NamesSought | null {
  // The newest files are listed before anything is typed.
  if (scope?.key === "files") return { find: query, of: "fileNames" };
  if (query.trim() === "") return null;
  if (scope === undefined) return { find: query, of: "names" };
  return scope.key === "tasks" ? { find: query, of: "taskNames" } : null;
}

/**
 * What the daemon found by its name, less the tasks `shown` above, and the way on to all that the
 * Notebook finds, the text of its files too.
 */
function namesFound(
  { names: found }: GoToSources,
  query: string,
  scope: PaletteScope | undefined,
  shown: readonly PaletteItem[],
): PaletteGroup {
  const late = { id: "names", label: "In the notebook", isLate: true };
  if (found === null || namesSought(query, scope) === null) return { ...late, items: [] };
  const above = new Set(shown.map(({ id }) => id));
  const items = found.names.map(nameItem).filter(({ id }) => !above.has(id));
  const words = query.trim();
  const all = {
    id: `search:${words}`,
    kind: "Search",
    label: `All results for “${words}”`,
    detail: found.hasFailed
      ? "In the Notebook, as its names can't be read now"
      : "In the Notebook, with what is written in files",
  };
  const isOffered = words !== "" && scope?.key !== "tasks";
  return {
    ...late,
    items: [
      ...items.slice(0, scope === undefined ? NAMES_AMONG : NAMES_SCOPED),
      ...(isOffered ? [all] : []),
    ],
  };
}

function shellItems(sources: GoToSources, query: string): PaletteItem[] {
  const labelOf = (id: string) => sources.agents.find((a) => a.id === id)?.label ?? "an agent";
  const open = sources.shells.filter(({ state }) => !GONE.has(state));
  return foundByName(
    open,
    query,
    ({ label }) => label,
    ({ cwd }) => [cwd],
  ).map(({ id, label, cwd, linkedAgentId }) => {
    const shell = { id: `shell:${id}`, label };
    if (linkedAgentId === null) return { ...shell, detail: cwd };
    const agent = labelOf(linkedAgentId);
    return {
      ...shell,
      detail: `with ${agent}`,
      said: { detail: `with ${saidAgent(agent)}` },
    };
  });
}

const agentCount = ({ agents }: GoToProject) =>
  agents.length === 0
    ? "No agents"
    : `${agents.length} ${agents.length === 1 ? "agent" : "agents"} · active now`;

function projectItems(sources: GoToSources, query: string): PaletteItem[] {
  return foundByName(sources.projects, query, ({ name }) => name).map((p) => ({
    id: `project:${p.id}`,
    label: p.name,
    detail: agentCount(p),
  }));
}

function actionItems(sources: GoToSources, query: string): PaletteItem[] {
  const hit = holds(query);
  const isWorded = wordedBy(query);
  const offered = APP_KEY_TABLE.filter(
    (row) =>
      row.action !== "goto" &&
      // It closes the shell focus is in, and Go to has taken focus.
      row.action !== "shell.close" &&
      // The projects are listed as such, and so are all of them.
      row.action !== ALL_ACTION &&
      !isProjectAction(row.action) &&
      sources.actions.has(row.action),
  );
  return inTurn(
    offered,
    ({ label }) => hit(label),
    ({ label }) => isWorded(label),
  ).map((row) => {
    const chord = chordFor(row.action, sources.bindings);
    return { id: `action:${row.action}`, label: row.label, ...(chord !== undefined && { chord }) };
  });
}

const group = (id: string, label: string, items: readonly PaletteItem[]): PaletteGroup => ({
  id,
  label,
  items,
});

/**
 * What Go to shows for `query` in `scope`. With nothing typed and no scope, the first few actions
 * and then the agents; projects, tasks and shells only once something is typed, or in their scope.
 * A task whose short id is all that was typed comes before everything else. What the daemon finds by
 * its name comes later, and so below all that.
 */
export function goToResults(
  sources: GoToSources,
  query: string,
  scope: PaletteScope | undefined,
): PaletteGroup[] {
  const projects = group("projects", "Project", projectItems(sources, query));
  const agents = group("agents", "Agent", agentItems(sources, query));
  const found = taskItems(sources, query);
  const tasks = group(
    "tasks",
    "Task",
    found.slice(0, scope === undefined ? TASKS_AMONG : TASKS_SCOPED),
  );
  const shells = group("shells", "Shell", shellItems(sources, query));
  const actions = group("actions", "Action", actionItems(sources, query));
  const names = (shown: readonly PaletteItem[]) => namesFound(sources, query, scope, shown);
  if (scope?.key === "files") return [names([])];
  if (scope?.key === "tasks") return [tasks, names(tasks.items)];
  if (scope !== undefined)
    return [projects, agents, shells, actions].filter((g) => g.id === scope.key);
  if (query.trim() === "") {
    return [group("actions", "Action", actions.items.slice(0, FIRST_ACTIONS)), agents];
  }
  const typed = isTypedId(query);
  const isTask = sources.tasks.some(({ shortId }) => typed(shortId));
  const own = [projects, agents, tasks, shells, actions];
  return [...firstOf(own, (g) => isTask && g === tasks), names(tasks.items)];
}

/** What picking an item does: an action, as its key does it, a move, a switch, or an agent's shell. */
export type GoToTarget =
  | { readonly kind: "action"; readonly action: AppAction }
  | { readonly kind: "route"; readonly route: Route }
  | { readonly kind: "search"; readonly find: string }
  | { readonly kind: "project"; readonly project: GoToProject }
  | { readonly kind: "shell"; readonly id: string; readonly agentId: string };

const isAction = (name: string): name is AppAction =>
  APP_KEY_TABLE.some((row) => row.action === name);

/**
 * Where the item `id` goes: an agent, a task, a folder or a file to its page, a standalone shell to its own, and an
 * agent's shell to that agent's room, a project to itself; undefined for an id Go to didn't make, or
 * a shell or project no longer there.
 */
export function targetOf(id: string, sources: GoToSources): GoToTarget | undefined {
  const [kind = "", ...rest] = id.split(":");
  const name = rest.join(":");
  if (kind === "action") return isAction(name) ? { kind, action: name } : undefined;
  if (kind === "agent") return { kind: "route", route: { name: "agent", id: name } };
  if (kind === "task") return { kind: "route", route: taskRoute(name, null) };
  if (kind === "file") return { kind: "route", route: { name: "notebook-file", path: name } };
  if (kind === "folder") return { kind: "route", route: { name: "notebook-folder", path: name } };
  if (kind === "search") return { kind, find: name };
  if (kind === "project") {
    const project = sources.projects.find((p) => p.id === name);
    return project && { kind, project };
  }
  if (kind !== "shell") return undefined;
  const shell = sources.shells.find((s) => s.id === name);
  if (shell === undefined) return undefined;
  const { linkedAgentId: agentId } = shell;
  if (agentId !== null) return { kind, id: name, agentId };
  return { kind: "route", route: { name: "shell", id: name } };
}
