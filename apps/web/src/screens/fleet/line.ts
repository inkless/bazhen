import type {
  ActivityValue,
  AgentListRow,
  AgentState,
  PresetDefinition,
  StartPhase,
} from "@bazhen/protocol/web";
import type { LampState, Tone } from "@bazhen/web-ui/tone.ts";
import { presetOf } from "../../subjects/presets.ts";

/** One agent as its fleet line shows it: the part of the fleet view's row it reads. */
export type FleetLine = Pick<
  AgentListRow,
  | "id"
  | "label"
  | "activity"
  | "needsYou"
  | "labels"
  | "headline"
  | "startPhase"
  | "stateChangedAt"
  | "contextUsedPercent"
  | "model"
  | "pinned"
  | "remote"
> & { state: LineState };

/** An agent's state, or that it has ended with how not known yet. */
export type LineState = AgentState | "ended";

/** A line with its agent's project, what it has in the background, and what renaming it needs. */
export type FleetRow = FleetLine &
  Pick<AgentListRow, "name" | "harness" | "project" | "background">;

export type Lamped = { lamp: LampState; word: string };

const BY_STATE: Readonly<Record<Exclude<LineState, "running">, Lamped>> = {
  starting: { lamp: "starting", word: "starting" },
  exited: { lamp: "idle", word: "exited" },
  unknown: { lamp: "idle", word: "unknown" },
  lost: { lamp: "lost", word: "lost" },
  closing: { lamp: "closing", word: "closing" },
  closed: { lamp: "idle", word: "closed" },
  failed: { lamp: "failed-to-start", word: "failed to start" },
  ended: { lamp: "idle", word: "ended" },
};

const BY_PHASE: Readonly<Record<StartPhase, Lamped>> = {
  installing: { lamp: "starting", word: "installing" },
  launching: { lamp: "starting", word: "starting" },
};

const NEEDS_YOU: Lamped = { lamp: "needs-you", word: "needs you" };

/** One whose computer can't be reached: what it does there isn't known. */
const NO_CONNECTION: Lamped = { lamp: "idle", word: "no connection" };

const BY_ACTIVITY: Readonly<Record<ActivityValue, Lamped>> = {
  working: { lamp: "working", word: "working" },
  waiting_input: NEEDS_YOU,
  needs_approval: NEEDS_YOU,
  idle: { lamp: "idle", word: "idle" },
  done: { lamp: "finished", word: "finished" },
  failed: { lamp: "failing", word: "failing" },
  limited: { lamp: "failing", word: "limited" },
  unknown: { lamp: "idle", word: "unknown" },
};

/**
 * What the line's lamp shows, and the word beside it. An ended agent shows its end, as nothing it
 * waits on can be answered; then something waiting on the owner outranks everything; then the
 * agent's life (starting, and what that start is doing; lost, …); then, while it runs, what its
 * harness last reported.
 */
export function lampOf(
  line: Pick<FleetLine, "state" | "activity" | "needsYou" | "startPhase" | "remote">,
): Lamped {
  if (line.needsYou && !ended(line.state)) return NEEDS_YOU;
  if (line.state === "starting" && line.startPhase !== null) return BY_PHASE[line.startPhase];
  if (line.state !== "running") return BY_STATE[line.state];
  if (line.remote && line.activity === "unknown") return NO_CONNECTION;
  return BY_ACTIVITY[line.activity ?? "idle"];
}

/** Closed, failed to start, or gone with neither known: the line is drawn dimmed. */
export const ended = (state: LineState): boolean =>
  state === "closed" || state === "failed" || state === "ended";

/**
 * When the line last said something new: the later of its headline and what its lamp shows, or
 * whichever of them is a time when the other isn't.
 */
export function changedAt(line: Pick<FleetLine, "headline" | "stateChangedAt">): string {
  const { headline, stateChangedAt } = line;
  if (headline === null || Number.isNaN(Date.parse(headline.at))) return stateChangedAt;
  return Date.parse(headline.at) > Date.parse(stateChangedAt) ||
    Number.isNaN(Date.parse(stateChangedAt))
    ? headline.at
    : stateChangedAt;
}

/**
 * How long ago `at` was by `now`, in its largest whole unit, short: `12s`, `4m`, `2h`, `3d`, `1w`.
 * Nothing for a time it can't read.
 */
export function since(at: string, now: number): string {
  const then = Date.parse(at);
  if (Number.isNaN(then)) return "";
  const seconds = Math.floor((now - then) / 1000);
  if (seconds < 1) return "now";
  if (seconds < 60) return `${seconds}s`;
  const minutes = Math.floor(seconds / 60);
  if (minutes < 60) return `${minutes}m`;
  const hours = Math.floor(minutes / 60);
  if (hours < 24) return `${hours}h`;
  const days = Math.floor(hours / 24);
  return days < 7 ? `${days}d` : `${Math.floor(days / 7)}w`;
}

/** How long ago `at` was, to follow a verb. Nothing for a time it can't read. */
export function ago(at: string, now: number): string {
  const passed = since(at, now);
  if (passed === "") return "";
  return passed === "now" ? "just now" : `${passed} ago`;
}

/**
 * How often the ages of `lines` move on, in ms: each second while one of them is counted in
 * seconds, and otherwise as fine as minutes read.
 */
export const paceOf =
  (lines: readonly Pick<FleetLine, "headline" | "stateChangedAt">[]) =>
  (now: number): number =>
    lines.some((line) => now - Date.parse(changedAt(line)) < 60_000) ? 1000 : 30_000;

/** The context meter's tone: caution from 80% used, attention from 95%. */
export function contextTone(percent: number): Tone {
  if (percent >= 95) return "attention";
  return percent >= 80 ? "caution" : "neutral";
}

/**
 * What an agent's preset is called: its title, or its key for one there is no more or that isn't read
 * yet; null for an agent with no preset.
 */
export function presetNameOf(
  line: Pick<FleetLine, "labels">,
  preset: Pick<PresetDefinition, "title"> | undefined,
): string | null {
  if (preset !== undefined) return preset.title;
  const key = presetOf(line);
  return key === null ? null : key.charAt(0).toUpperCase() + key.slice(1);
}
