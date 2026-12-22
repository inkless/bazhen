import type { AgentState, HarnessId, Role } from "@bazhen/protocol/web";
import type { FleetLine } from "../fleet/line.ts";

/** What the head says of an agent: its lamp's facts, its name, and where and as what it works. */
export type AgentSummary = Pick<FleetLine, "name" | "state" | "activity" | "needsYou" | "role"> & {
  /** Null for an agent in no project, which is known by its directory instead. */
  project: string | null;
  cwd: string;
  harness: HarnessId;
};

const HARNESSES: Readonly<Record<string, string>> = {
  "claude-code": "Claude Code",
  codex: "Codex",
};

/** A harness by its product's name, or by its id where it has none here. */
export const harnessName = (harness: HarnessId): string => HARNESSES[harness] ?? harness;

/** Every role by name: Plain for an agent launched with none. */
export const roleName = (role: Role | null): string =>
  role === null ? "Plain" : role.charAt(0).toUpperCase() + role.slice(1);

/** The head's second part: role, project (or that there is none, and the directory), harness. */
export function subtitleOf(agent: AgentSummary): string {
  const place = agent.project === null ? ["No project", agent.cwd] : [agent.project];
  return [roleName(agent.role), ...place, harnessName(agent.harness)].join(" · ");
}

/** Why an agent has no terminal to show, and what comes next. */
export type NoTerminal = { title: string; next: string };

const NO_TERMINAL: Readonly<Record<AgentState, NoTerminal | null>> = {
  starting: { title: "Starting.", next: "Its terminal opens here once it runs." },
  running: null,
  exited: null,
  unknown: null,
  lost: {
    title: "Lost its terminal.",
    next: "The machine or the process holding it went away. Relaunch it from Details.",
  },
  closing: null,
  closed: { title: "Closed.", next: "Its terminal ended with it." },
  failed: { title: "Failed to start.", next: "It never had a terminal." },
};

/** The words in place of the terminal of an agent in `state`, or null where it has one. */
export const withoutTerminal = (state: AgentState): NoTerminal | null => NO_TERMINAL[state];
