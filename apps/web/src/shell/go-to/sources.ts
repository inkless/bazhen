import type { AppKey } from "@bazhen/protocol/web";
import type { PaletteGroup, PaletteItem } from "@bazhen/web-ui/CommandPalette.tsx";
import type { PaletteScope } from "@bazhen/web-ui/palette-scope.ts";
import { APP_KEY_TABLE, type AppAction, chordFor, isProjectAction } from "../keys/table.ts";
import { saidAgent } from "../../subjects/agent-name.tsx";
import type { NamedFile } from "../../subjects/notebook.ts";
import { type Fit, placedBy, plain } from "../../subjects/place.ts";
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
  /** The newest first. */
  readonly files: readonly NamedFile[];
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
    what: "Open tasks, and any finished in the last 24 hours",
  },
  { key: "projects", char: "!", word: "project", name: "Projects", what: "Projects" },
  { key: "shells", char: "$", word: "shell", name: "Shells", what: "Shells, yours and agents'" },
  { key: "files", char: "/", word: "file", name: "Files", what: "Files in the notebook" },
];

/** How many actions show before the agents while nothing is typed. */
const FIRST_ACTIONS = 6;

/** How many tasks show among other finds, and in their own scope. */
const TASKS_AMONG = 5;
const TASKS_SCOPED = 30;

/** How many files show among other finds, and in their own scope. */
const FILES_AMONG = 5;
const FILES_SCOPED = 30;

/** Shells that can't be gone to: lost with their holder, or closed. */
const GONE: ReadonlySet<string> = new Set(["lost", "closed"]);

const holds = (query: string) => {
  const wanted = query.trim().toLowerCase();
  return (...texts: readonly (string | null | undefined)[]) =>
    texts.some((text) => text?.toLowerCase().includes(wanted) === true);
};

/** Whether a name is all that was typed, in capitals or not; an agent's empty name never is. */
const isTyped = (query: string) => {
  const typed = query.trim().toUpperCase();
  return (name: string | null) => typed !== "" && name?.toUpperCase() === typed;
};

/** Those `isFirst` holds for before the rest, each in the order they came. */
const firstOf = <T>(items: readonly T[], isFirst: (item: T) => boolean): T[] => [
  ...items.filter(isFirst),
  ...items.filter((item) => !isFirst(item)),
];

/** The agents found by their name, project or headline, those named by what was typed first. */
function agentItems(sources: GoToSources, query: string): PaletteItem[] {
  const hit = holds(query);
  const typed = isTyped(query);
  const found = sources.agents.filter(({ label, name, project, headline }) =>
    hit(label, name, project, headline?.text),
  );
  return firstOf(found, ({ name }) => typed(name)).map(({ id, label, project, headline }) => {
    const detail = [project, headline?.text].filter((part) => part != null).join(" · ");
    const said = { label: saidAgent(label) };
    return { id: `agent:${id}`, label, said, ...(detail !== "" && { detail }) };
  });
}

/** Whether a short id is all that was typed, with its dash or without. */
const isTypedId = (query: string) => {
  const typed = plain(query.trim());
  return (shortId: string | null) => shortId !== null && plain(shortId) === typed;
};

/**
 * The tasks found, the one whose short id is all that was typed first: Enter opens the first. Those
 * found only by a short id typed without its dash are last.
 */
function taskItems(sources: GoToSources, query: string): PaletteItem[] {
  const hit = holds(query);
  const typed = isTypedId(query);
  const start = plain(query.trim());
  const named = sources.tasks.filter((task) => hit(taskName(task)));
  const others = sources.tasks.filter(
    (task) =>
      task.shortId !== null && plain(task.shortId).startsWith(start) && !named.includes(task),
  );
  const found = [...named, ...others];
  return firstOf(found, ({ shortId }) => typed(shortId)).map(({ id, shortId, title }) => ({
    id: `task:${shortId ?? id}`,
    label: shortId ?? title,
    ...(shortId !== null && { detail: title }),
  }));
}

/** The files found, and whether what is typed is where they are, not words they have. */
type FoundFiles = { readonly items: readonly PaletteItem[]; readonly isPlace: boolean };

/**
 * The files found by their path in their folder, and then those found by whose folder it is as well,
 * the best fit first. The one whose place is typed whole is the first of all.
 */
function filesFound(sources: GoToSources, query: string): FoundFiles {
  const hit = holds(query);
  const fits = placedBy(query);
  const own: NamedFile[] = [];
  const placed: Readonly<Record<Fit, NamedFile[]>> = { 0: [], 1: [], 2: [], 3: [] };
  for (const file of sources.files) {
    const fit = fits(file);
    if (fit !== 0 && hit(file.path)) own.push(file);
    else if (fit !== undefined) placed[fit].push(file);
  }
  const found = [...placed[0], ...own, ...placed[1], ...placed[2], ...placed[3]];
  return {
    items: found.map(({ place, path, folder }) => ({
      id: `file:${place}`,
      label: path,
      detail: folder,
    })),
    isPlace: placed[0].length > 0 || (query.includes("/") && found.length > 0),
  };
}

function shellItems(sources: GoToSources, query: string): PaletteItem[] {
  const hit = holds(query);
  const labelOf = (id: string) => sources.agents.find((a) => a.id === id)?.label ?? "an agent";
  return sources.shells
    .filter((s) => !GONE.has(s.state) && hit(s.label, s.cwd))
    .map(({ id, label, cwd, linkedAgentId }) => {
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
  const hit = holds(query);
  return sources.projects
    .filter((p) => hit(p.name))
    .map((p) => ({ id: `project:${p.id}`, label: p.name, detail: agentCount(p) }));
}

function actionItems(sources: GoToSources, query: string): PaletteItem[] {
  const hit = holds(query);
  return APP_KEY_TABLE.filter(
    (row) =>
      row.action !== "goto" &&
      // It closes the shell focus is in, and Go to has taken focus.
      row.action !== "shell.close" &&
      !isProjectAction(row.action) &&
      sources.actions.has(row.action) &&
      hit(row.label),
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
 * and then the agents; projects, tasks, shells and files only once something is typed, or in their scope.
 * A task whose short id is all that was typed comes before everything else, as does a file whose place is.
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
  const { items: named, isPlace } = filesFound(sources, query);
  const files = group(
    "files",
    "File",
    named.slice(0, scope === undefined ? FILES_AMONG : FILES_SCOPED),
  );
  const shells = group("shells", "Shell", shellItems(sources, query));
  const actions = group("actions", "Action", actionItems(sources, query));
  if (scope !== undefined)
    return [projects, agents, tasks, shells, files, actions].filter((g) => g.id === scope.key);
  if (query.trim() === "") {
    return [group("actions", "Action", actions.items.slice(0, FIRST_ACTIONS)), agents];
  }
  const typed = isTypedId(query);
  const isTask = sources.tasks.some(({ shortId }) => typed(shortId));
  return firstOf(
    [projects, agents, tasks, shells, files, actions],
    (g) => (isTask && g === tasks) || (isPlace && g === files),
  );
}

/** What picking an item does: an action, as its key does it, a move, a switch, or an agent's shell. */
export type GoToTarget =
  | { readonly kind: "action"; readonly action: AppAction }
  | { readonly kind: "route"; readonly route: Route }
  | { readonly kind: "project"; readonly project: GoToProject }
  | { readonly kind: "shell"; readonly id: string; readonly agentId: string };

const isAction = (name: string): name is AppAction =>
  APP_KEY_TABLE.some((row) => row.action === name);

/**
 * Where the item `id` goes: an agent, a task or a file to its page, a standalone shell to its own, and an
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
