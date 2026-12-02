import { describe, expect, it } from "vitest";
import { readState } from "./read-state.ts";

describe("readState", () => {
  const snapshot = {
    epoch: "e",
    eventId: 0,
    environments: [],
    agents: [],
    attention: [],
    messages: [],
  };

  it("reads a 200's body as the state", () => {
    expect(readState({ status: 200, body: snapshot }).eventId).toBe(0);
  });

  it("names the status and the body of an answer that isn't 200, rather than what it lacks", () => {
    const refused = {
      status: 503,
      body: { error: { code: "unavailable", message: "the caller's process wasn't read in time" } },
    };
    expect(() => readState(refused)).toThrow(
      `GET /v1/state answered 503: ${JSON.stringify(refused.body)}`,
    );
  });

  it("cuts a long body short, so one answer can't flood the log", () => {
    const thrown = (() => {
      try {
        readState({ status: 500, body: "x".repeat(10_000) });
      } catch (error) {
        return String(error);
      }
      return "";
    })();
    expect(thrown).toContain('GET /v1/state answered 500: "xxx');
    expect(thrown.length).toBeLessThan(2_200);
  });
});
