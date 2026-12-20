import { HealthResponse, type RuntimeReportState } from "@bazhen/protocol/web";
import type { Tone } from "@bazhen/web-ui/tone.ts";

const Spoken = HealthResponse.pick({ protocolId: true });

/**
 * Whether a `/v1/health` reply comes from a daemon speaking another protocol than `ours`. A reply
 * without one comes from a daemon of another build too.
 */
export function isAnotherBuild(health: unknown, ours: string): boolean {
  const spoken = Spoken.safeParse(health);
  return !spoken.success || spoken.data.protocolId !== ours;
}

/** The tone of each state a runtime reports: one that can't be reached is danger. */
export const RUNTIME_TONE: Readonly<Record<RuntimeReportState, Tone>> = {
  healthy: "positive",
  "not-running": "neutral",
  unreachable: "danger",
};
