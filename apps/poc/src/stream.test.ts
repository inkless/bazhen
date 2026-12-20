import { describe, expect, it } from "vitest";
import { heard } from "./stream.ts";

/** An event frame of `type`, as the daemon sends one. */
function event(type: string): string {
  return JSON.stringify({
    type: "event",
    event: {
      id: 7,
      ts: "2026-11-01T00:00:00.000Z",
      type,
      entityType: "task",
      entityId: "task_1",
      actor: "human",
      causationId: null,
      correlationId: null,
      payload: {},
    },
  });
}

describe("heard", () => {
  it("takes an event of a type this page doesn't know as a change, keeping the stream", () => {
    expect(heard(event("task.exploded"))).toBe("changed");
  });

  it("takes a reset as the stream's end", () => {
    expect(heard(JSON.stringify({ type: "reset", reason: "stale" }))).toBe("reset");
  });
});
