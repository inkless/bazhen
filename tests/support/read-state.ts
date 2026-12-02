import { StateSnapshot } from "@bazhen/protocol/web";

/** How much of a refused `/v1/state`'s body its error quotes. */
const REFUSAL_QUOTED = 2048;

/**
 * The state a `/v1/state` answer carries. One that isn't 200 throws with its status and body:
 * parsed as a snapshot, an error body would only say which fields it lacks.
 */
export function readState(answer: { status: number; body: unknown }): StateSnapshot {
  if (answer.status !== 200) {
    const body = JSON.stringify(answer.body) ?? String(answer.body);
    throw new Error(`GET /v1/state answered ${answer.status}: ${body.slice(0, REFUSAL_QUOTED)}`);
  }
  return StateSnapshot.parse(answer.body);
}
