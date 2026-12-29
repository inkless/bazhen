import { type AppAction, DEFAULT_BINDINGS } from "../keys/table.ts";
import type { GoToAgent, GoToProject, GoToShell, GoToSources, GoToTask } from "./sources.ts";

/** An agent at work in project lark, or what `over` makes of it. */
export function goToAgent(id: string, over: Partial<GoToAgent> = {}): GoToAgent {
  return {
    id,
    label: `@${id.replace(/^agent_/, "")}`,
    name: id.replace(/^agent_/, ""),
    project: "lark",
    headline: { text: "Writing the merge step's tests; two of five pass." },
    ...over,
  };
}

/** A running standalone shell in ~/workspace/notes, or what `over` makes of it. */
export function goToShell(id: string, over: Partial<GoToShell> = {}): GoToShell {
  return {
    id,
    label: "notes",
    cwd: "~/workspace/notes",
    linkedAgentId: null,
    state: "running",
    ...over,
  };
}

/** The task of short id LK-`n`, or what `over` makes of it. */
export function goToTask(n: number, over: Partial<GoToTask> = {}): GoToTask {
  return { id: `task_${n}`, shortId: `LK-${n}`, title: `Task ${n}`, ...over };
}

/** A project with `agents` live agents. */
export function goToProject(name: string, agents: number): GoToProject {
  return { id: `project_${name}`, name, agents: Array.from({ length: agents }, () => null) };
}

const ALL_ACTIONS: readonly AppAction[] = [
  "needs-you",
  "tasks",
  "fleet.toggle",
  "details.toggle",
  "shortcuts",
];

/** Two agents in lark and one in fern, a shell of each kind, and every action of the shell. */
export function goToSources(over: Partial<GoToSources> = {}): GoToSources {
  return {
    agents: [
      goToAgent("agent_lark-lead", { headline: { text: "Reviewing the sync PR's second round" } }),
      goToAgent("agent_lark-worker"),
      goToAgent("agent_fern-reviewer", {
        project: "fern",
        headline: { text: "Waiting on CI for the last push" },
      }),
    ],
    tasks: [],
    shells: [
      goToShell("term_notes"),
      goToShell("term_tests", {
        label: "lark · pnpm test",
        cwd: "~/workspace/lark",
        linkedAgentId: "agent_lark-worker",
      }),
    ],
    names: null,
    projects: [],
    actions: new Set(ALL_ACTIONS),
    bindings: DEFAULT_BINDINGS,
    ...over,
  };
}
