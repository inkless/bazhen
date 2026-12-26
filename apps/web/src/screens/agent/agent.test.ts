import { describe, expect, it } from "vitest";
import { agentSummary, wireCard, wireId, wireLive } from "./agent.fixture.ts";
import { openTerminal, subtitleOf, summaryOf, withoutTerminal } from "./agent.ts";

describe("subtitleOf", () => {
  it("names an agent's role, project and harness", () => {
    expect(subtitleOf(agentSummary())).toBe("Worker · lark · Claude Code");
  });

  it("names the launcher an agent was started through in place of its harness", () => {
    expect(subtitleOf(agentSummary({ launcher: "claude-gateway" }))).toBe(
      "Worker · lark · claude-gateway",
    );
  });

  it("gives an agent in no project by its directory, and one with no role as Plain", () => {
    expect(subtitleOf(agentSummary({ preset: null, project: null, harness: "codex" }))).toBe(
      "Plain · No project · /home/ada/src/lark · Codex",
    );
  });
});

describe("summaryOf", () => {
  it("calls an agent by its name after an @, and one with no name by its project", () => {
    const rest = { live: wireLive(), attentionCount: 0, shells: [], shellCount: 0 };
    const labels = ["LK-214", ""].map(
      (name) =>
        summaryOf({ ...rest, messages: [], messageCount: 0, card: wireCard({ name }) }, null).label,
    );
    expect(labels).toEqual(["@LK-214", `lark (${wireId("agent", 1).slice(-6)})`]);
  });

  it("takes the agent's role from its label", () => {
    const rest = {
      live: wireLive(),
      attentionCount: 0,
      shells: [],
      shellCount: 0,
      messages: [],
      messageCount: 0,
    };
    const presets = [{ role: "lead" }, {}].map(
      (labels) => summaryOf({ ...rest, card: wireCard({ labels }) }, null).preset,
    );
    expect(presets).toEqual(["lead", null]);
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

const TERMINAL_STATES = [
  null,
  "creating",
  "running",
  "exited",
  "unknown",
  "lost",
  "closing",
  "closed",
  "failed",
] as const;

/** The terminal states in which an agent, as `over` has it, has its terminal opened. */
const openedIn = (over: Parameters<typeof wireCard>[0]) =>
  TERMINAL_STATES.filter(
    (terminalState) => openTerminal(wireCard({ ...over, terminalState })) !== null,
  );

describe("openTerminal", () => {
  it("opens a starting agent's terminal only while it runs, whatever commands it takes", () => {
    expect([
      openedIn({ state: "starting", commands: [] }),
      openedIn({ state: "starting", commands: ["close", "signal"] }),
    ]).toEqual([["running"], ["running"]]);
  });

  it.each(["running", "exited", "unknown", "lost", "closing", "closed", "failed"] as const)(
    "gives the terminal of an agent that is %s, whatever that terminal's state",
    (state) => {
      expect(openedIn({ state, commands: [] })).toEqual(TERMINAL_STATES);
    },
  );

  it("names the terminal and its generation, and none for an agent without one", () => {
    expect([
      openTerminal(wireCard()),
      openTerminal(wireCard({ terminalId: null, terminalState: null })),
      openTerminal(wireCard({ generation: null })),
    ]).toEqual([{ id: wireId("term", 1), generation: 3 }, null, null]);
  });
});
