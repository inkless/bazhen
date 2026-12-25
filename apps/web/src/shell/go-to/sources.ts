import type { AppKey } from "@bazhen/protocol/web";
import type { PaletteGroup, PaletteItem } from "@bazhen/web-ui/CommandPalette.tsx";
import type { PaletteScope } from "@bazhen/web-ui/palette-scope.ts";
import { APP_KEY_TABLE, type AppAction, chordFor, isProjectAction } from "../keys/table.ts";
import type { Route } from "../routes.ts";

/** An agent as Go to finds it: the fields of the agents view's row it reads. */
export interface GoToAgent {
  readonly id: string;
  readonly label: string;
  readonly name: string;
  readonly project: string | null;
  readonly headline: { readonly text: string } | null;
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
  readonly shells: readonly GoToShell[];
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
  { key: "projects", char: "!", word: "project", name: "Projects", what: "Projects" },
  { key: "shells", char: "$", word: "shell", name: "Shells", what: "Shells, yours and agents'" },
];

/** How many actions show before the agents while nothing is typed. */
const FIRST_ACTIONS = 6;

/** Shells that can't be gone to: lost with their holder, or closed. */
const GONE: ReadonlySet<string> = new Set(["lost", "closed"]);

const holds = (query: string) => {
  const wanted = query.trim().toLowerCase();
  return (...texts: readonly (string | null | undefined)[]) =>
    texts.some((text) => text?.toLowerCase().includes(wanted) === true);
};

function agentItems(sources: GoToSources, query: string): PaletteItem[] {
  const hit = holds(query);
  return sources.agents
    .filter((a) => hit(a.label, a.name, a.project, a.headline?.text))
    .map((a) => {
      const detail = [a.project, a.headline?.text].filter((part) => part != null).join(" · ");
      return { id: `agent:${a.id}`, label: a.label, ...(detail !== "" && { detail }) };
    });
}

function shellItems(sources: GoToSources, query: string): PaletteItem[] {
  const hit = holds(query);
  const labelOf = (id: string) => sources.agents.find((a) => a.id === id)?.label ?? "an agent";
  return sources.shells
    .filter((s) => !GONE.has(s.state) && hit(s.label, s.cwd))
    .map((s) => ({
      id: `shell:${s.id}`,
      label: s.label,
      detail: s.linkedAgentId === null ? s.cwd : `with ${labelOf(s.linkedAgentId)}`,
    }));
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
 * and then the agents; projects and shells only once something is typed, or in their scope.
 */
export function goToResults(
  sources: GoToSources,
  query: string,
  scope: PaletteScope | undefined,
): PaletteGroup[] {
  const projects = group("projects", "Project", projectItems(sources, query));
  const agents = group("agents", "Agent", agentItems(sources, query));
  const shells = group("shells", "Shell", shellItems(sources, query));
  const actions = group("actions", "Action", actionItems(sources, query));
  if (scope !== undefined)
    return [projects, agents, shells, actions].filter((g) => g.id === scope.key);
  if (query.trim() === "") {
    return [group("actions", "Action", actions.items.slice(0, FIRST_ACTIONS)), agents];
  }
  return [projects, agents, shells, actions];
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
 * Where the item `id` goes: an agent to its page, a standalone shell to its own, and an agent's
 * shell to that agent's room, a project to itself; undefined for an id Go to didn't make, or a shell or
 * project no longer there.
 */
export function targetOf(id: string, sources: GoToSources): GoToTarget | undefined {
  const [kind = "", ...rest] = id.split(":");
  const name = rest.join(":");
  if (kind === "action") return isAction(name) ? { kind, action: name } : undefined;
  if (kind === "agent") return { kind: "route", route: { name: "agent", id: name } };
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
