import type { FleetLine } from "./line.ts";

/** The clock the fixtures' times are counted to. */
export const NOW = Date.parse("2026-12-20T10:05:00Z");

/** `seconds` before `NOW`, as the protocol writes a time. */
export const ago = (seconds: number) => new Date(NOW - seconds * 1000).toISOString();

/** A running agent at work on a task, or what `over` makes of it. */
export function fleetLine(id: string, over: Partial<FleetLine> = {}): FleetLine {
  return {
    id,
    name: id,
    state: "running",
    activity: "working",
    needsYou: false,
    role: "worker",
    taskTitle: "Sync conflicts resolve without a reload",
    headline: { text: "Writing the merge step's tests; two of five pass.", at: ago(12) },
    stateChangedAt: ago(240),
    contextUsedPercent: 41,
    ...over,
  };
}
