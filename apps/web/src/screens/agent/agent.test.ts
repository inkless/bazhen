import { describe, expect, it } from "vitest";
import { agentSummary, wireCard, wireId } from "./agent.fixture.ts";
import { openTerminal, subtitleOf, withoutTerminal } from "./agent.ts";

describe("subtitleOf", () => {
  it("names an agent's role, project and harness", () => {
    expect(subtitleOf(agentSummary())).toBe("Worker · lark · Claude Code");
  });

  it("gives an agent in no project by its directory, and one with no role as Plain", () => {
    expect(subtitleOf(agentSummary({ role: null, project: null, harness: "codex" }))).toBe(
      "Plain · No project · /home/ada/src/lark · Codex",
    );
  });
});

describe("withoutTerminal", () => {
  it("has words for exactly the states with no terminal", () => {
    const states = [
      "starting",
      "running",
      "exited",
      "unknown",
      "lost",
      "closing",
      "closed",
      "failed",
    ] as const;
    expect(states.filter((state) => withoutTerminal(state) !== null)).toEqual([
      "lost",
      "closed",
      "failed",
    ]);
  });
});

/** The terminal opened for a starting agent that takes `commands`. */
const starting = (commands: ("close" | "signal")[]) =>
  openTerminal(wireCard({ state: "starting", commands }));

describe("openTerminal", () => {
  it("opens a starting agent's terminal from when it runs, for a dialog that holds it there", () => {
    expect([starting(["close"]), starting(["close", "signal"])]).toEqual([
      null,
      { id: wireId("term", 1), generation: 3 },
    ]);
  });
});
