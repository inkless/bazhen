import { type AppAction, DEFAULT_BINDINGS } from "../keys/table.ts";
import type { GoToAgent, GoToShell, GoToSources } from "./sources.ts";

/** An agent at work in project lark, or what `over` makes of it. */
export function goToAgent(id: string, over: Partial<GoToAgent> = {}): GoToAgent {
  return {
    id,
    label: id.replace(/^agent_/, ""),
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

const ALL_ACTIONS: readonly AppAction[] = [
  "needs-you",
  "tasks",
  "fleet.focus",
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
    shells: [
      goToShell("term_notes"),
      goToShell("term_tests", {
        label: "lark · pnpm test",
        cwd: "~/workspace/lark",
        linkedAgentId: "agent_lark-worker",
      }),
    ],
    actions: new Set(ALL_ACTIONS),
    bindings: DEFAULT_BINDINGS,
    ...over,
  };
}
