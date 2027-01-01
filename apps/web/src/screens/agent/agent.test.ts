import { describe, expect, it } from "vitest";
import { agentSummary, wireCard, wireId, wireLive } from "./agent.fixture.ts";
import {
  awayFrom,
  openTerminal,
  subtitleOf,
  summaryOf,
  waitsOn,
  withoutTerminal,
} from "./agent.ts";

describe("subtitleOf", () => {
  it("names an agent's role, project and harness", () => {
    expect(subtitleOf(agentSummary())).toBe("Worker · lark · Claude Code");
  });

  it("names the launcher an agent was started through in place of its harness", () => {
    expect(subtitleOf(agentSummary({ launcher: "claude-gateway" }))).toBe(
      "Worker · lark · claude-gateway",
    );
  });

  it("gives an agent in no project by its directory, and leaves a role out where it has none", () => {
    expect(subtitleOf(agentSummary({ preset: null, project: null, harness: "codex" }))).toBe(
      "No project · /home/ada/src/lark · Codex",
    );
  });
});

describe("awayFrom", () => {
  const observed = { source: "native", confidence: 1, observedAt: "2026-12-20T10:00:00Z" } as const;
  const unknown = { ...observed, value: "unknown" } as const;
  const there = { state: "running", remote: { folder: "/workspace/app" } } as const;

  it("says why only of one running elsewhere that can't be reached", () => {
    const detail = "devbox's command ended.";
    const said = [
      awayFrom(there, { ...unknown, detail }),
      awayFrom(there, unknown),
      awayFrom(there, { ...observed, value: "working", detail }),
      awayFrom({ ...there, state: "exited" }, { ...unknown, detail }),
      awayFrom({ ...there, remote: null }, { ...unknown, detail }),
      awayFrom(there, null),
    ];
    expect(said).toEqual([detail, "It isn't known why.", null, null, null, null]);
  });
});

describe("waitsOn", () => {
  const observed = { source: "native", confidence: 1, observedAt: "2026-12-20T10:00:00Z" } as const;
  const detail = "A session on its screen doesn't have this agent's mode yet.";

  it("gives an agent's words only while it waits on a person", () => {
    const said = (["waiting_input", "failed", "working"] as const).map((value) =>
      waitsOn({ ...observed, value, detail }),
    );
    expect(said).toEqual([detail, null, null]);
  });

  it("gives nothing for one that waits without words, or that has reported nothing", () => {
    expect([waitsOn({ ...observed, value: "waiting_input" }), waitsOn(null)]).toEqual([null, null]);
  });
});

describe("summaryOf", () => {
  it("calls an agent by its name after an @, and one with no name by its project", () => {
    const rest = { live: wireLive(), attentionCount: 0, shells: [], shellCount: 0 };
    const labels = ["LK-214", ""].map(
      (name) => summaryOf({ ...rest, messageCount: 0, card: wireCard({ name }) }, null).label,
    );
    expect(labels).toEqual(["@LK-214", `lark (${wireId("agent", 1).slice(-6)})`]);
  });

  it("gives one on another computer by its folder there", () => {
    const rest = { live: wireLive(), attentionCount: 0, shells: [], shellCount: 0 };
    const card = wireCard({ project: "", remote: { folder: "/workspace/app" } });
    const { cwd, remote } = summaryOf({ ...rest, messageCount: 0, card }, null);
    expect([cwd, remote]).toEqual(["/workspace/app", true]);
  });

  it("takes the agent's preset from its label", () => {
    const rest = {
      live: wireLive(),
      attentionCount: 0,
      shells: [],
      shellCount: 0,
      messageCount: 0,
    };
    const presets = [{ preset: "lead" }, {}].map(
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
