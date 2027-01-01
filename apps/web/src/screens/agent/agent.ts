import type {
  Activity,
  AgentState,
  AgentToldResponse,
  HarnessId,
  StartDetail,
  StartPhase,
} from "@bazhen/protocol/web";
import { agentLabel } from "../../subjects/agent-name.tsx";
import type { AgentDetail } from "../../subjects/agent.ts";
import { NO_PRESET, presetOf } from "../../subjects/presets.ts";
import type { FleetLine } from "../fleet/line.ts";

/** What the head says of an agent: its lamp's facts, what it is called, and where and as what it works. */
export type AgentSummary = Pick<FleetLine, "activity" | "needsYou" | "remote"> & {
  /** The key of the preset it was started from; null for none. */
  preset: string | null;
  state: AgentState;
  label: string;
  /** Null for an agent in no project, which is known by its directory instead. */
  project: string | null;
  cwd: string;
  harness: HarnessId;
  /** The launcher in `config.toml` its harness was started through; null for none. */
  launcher: string | null;
  /** What its start is doing, if that is worth saying. */
  starting: StartDetail | null;
};

const HARNESSES: Readonly<Record<string, string>> = {
  "claude-code": "Claude Code",
  codex: "Codex",
  opencode: "opencode",
};

/** A harness by its product's name, or by its id where it has none here. */
export const harnessName = (harness: HarnessId): string => HARNESSES[harness] ?? harness;

/**
 * What an agent was started as: its preset by name, or without one Minimal where it is known to be
 * told only a few words, or, as once, nothing; else Standard, which is told Bazhen's text.
 */
export function presetName(preset: string | null, told?: AgentToldResponse): string {
  if (preset !== null) return preset.charAt(0).toUpperCase() + preset.slice(1);
  const isMinimal = told?.kind === "nothing" || (told?.kind === "told" && told.minimal);
  return (isMinimal ? NO_PRESET.minimal : NO_PRESET.standard).title;
}

/**
 * The head's second part: its preset, as the list has it only where there is one, its project (or that
 * there is none, and the directory), and its harness or launcher.
 */
export function subtitleOf({ preset, project, cwd, harness, launcher }: AgentSummary): string {
  const as = preset === null ? [] : [presetName(preset)];
  const place = project === null ? ["No project", cwd] : [project];
  return [...as, ...place, launcher ?? harnessName(harness)].join(" · ");
}

/** Why an agent has no terminal to show, and what comes next. */
export type NoTerminal = { title: string; next: string };

const NO_TERMINAL: Readonly<Record<AgentState, NoTerminal | null>> = {
  starting: null,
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

/** Whether `code` says the daemon has no agent of the id asked for, or takes it for no id at all. */
export const isMissing = (code: string | null) =>
  code === "not_found" || code === "invalid_request";

/** An agent whose own row this build could read. */
export type ReadAgent = AgentDetail & { card: NonNullable<AgentDetail["card"]> };

/** What a person can do about a launcher that asks for a sign-in: it has nowhere to show that. */
export const MAY_WAIT_FOR_SIGN_IN =
  "If it needs you to sign in, run the launcher's command once in a terminal.";

/** What is said for an agent whose start is in each phase, in its harness's words. */
const IN_PHASE: Readonly<Record<StartPhase, (doing: string) => NoTerminal>> = {
  installing: (doing) => ({
    title: "Installing.",
    next: `First it is ${doing}. That happens once, and can take a few minutes.`,
  }),
  launching: (doing) => ({
    title: "Starting.",
    next: `It is ${doing}. ${MAY_WAIT_FOR_SIGN_IN}`,
  }),
};

/** What is said for an agent in `state` that may have a terminal, but whose terminal isn't there yet. */
export function noTerminalYet({
  state,
  starting,
}: Pick<AgentSummary, "state" | "starting">): NoTerminal {
  if (state !== "starting") {
    return { title: "No terminal yet.", next: "It opens here once Bazhen has one for it." };
  }
  if (starting === null) {
    return { title: "Starting.", next: "Its terminal opens here once it runs." };
  }
  return IN_PHASE[starting.phase](starting.doing);
}

/**
 * The terminal to open for an agent, if any. One still starting has it from when it runs, as only
 * the person can answer a trust or login dialog that holds it there. Before that the daemon
 * refuses its stream for good.
 */
export function openTerminal(card: ReadAgent["card"]): { id: string; generation: number } | null {
  const { state, terminalId, terminalState, generation } = card;
  if (terminalId === null || generation === null) return null;
  if (state === "starting" && terminalState !== "running") return null;
  return { id: terminalId, generation };
}

/** What an agent waits on a person for, where its harness says so in words; null otherwise. */
export const waitsOn = (activity: Activity | null | undefined): string | null =>
  activity?.value === "waiting_input" ? (activity.detail ?? null) : null;

/**
 * The effort an agent runs at. A harness that says its model says the effort with it, or none on a
 * model that takes none, so its launch's counts only before that.
 */
export const effortOf = (
  card: Pick<ReadAgent["card"], "effort">,
  usage: NonNullable<ReadAgent["live"]>["usage"] | undefined,
): string | null => (usage?.model === undefined ? card.effort : (usage.effort ?? null));

/** Why the computer a running agent works on can't be reached; null for one here, or while it can. */
export const awayFrom = (
  { state, remote }: Pick<ReadAgent["card"], "state" | "remote">,
  activity: Activity | null | undefined,
): string | null =>
  remote !== null && state === "running" && activity?.value === "unknown"
    ? (activity.detail ?? "It isn't known why.")
    : null;

/** What the head says of an agent its view shows, in the project named `project`, or in none. */
export function summaryOf(
  { card, live, attentionCount }: ReadAgent,
  project: string | null,
): AgentSummary {
  const { state, harness, launcher, starting, remote } = card;
  return {
    label: agentLabel(card, false),
    state,
    preset: presetOf(card),
    cwd: remote?.folder ?? card.cwd,
    remote: remote !== null,
    harness,
    launcher,
    starting,
    project,
    activity: live?.activity?.value ?? null,
    needsYou: (attentionCount ?? 0) > 0,
  };
}

/** What Details say while they are read. */
export const LOADING = "Loading the agent's details";

/**
 * How long Details wait for the agent's task and files once the agent is read: a little more than
 * they take, so that going from agent to agent is never held up by a read that is slow.
 */
export const MOST_MS = 250;
