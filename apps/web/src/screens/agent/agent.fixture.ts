import type { AgentSummary } from "./agent.ts";

/** A worker at work in a project, or what `over` makes of it. */
export const agentSummary = (over: Partial<AgentSummary> = {}): AgentSummary => ({
  name: "lark-3",
  state: "running",
  activity: "working",
  needsYou: false,
  role: "worker",
  project: "lark",
  cwd: "/home/ada/src/lark",
  harness: "claude-code",
  ...over,
});
