// @vitest-environment happy-dom
import { afterEach, describe, expect, it } from "vitest";
import { Terminal } from "../../terminal/Terminal.tsx";
import { AgentWell } from "./AgentWell.tsx";
import { AgentHead } from "./AgentHead.tsx";
import { agentSummary } from "./agent.fixture.ts";
import { clear, draw } from "./page.fixture.ts";

afterEach(clear);

describe("AgentHead", () => {
  it("says the agent's state in words beside its name, as its lamp only draws it", () => {
    const name = draw(AgentHead, { agent: agentSummary({ needsYou: true }) }).box.querySelector(
      "h1",
    );
    expect([name?.textContent, name?.getAttribute("aria-label")]).toEqual([
      "@lark-3",
      "agent lark-3, needs you",
    ]);
  });

  it("says who drives the terminal only when another view does", () => {
    const agent = agentSummary();
    const said = [null, "Driven from Ada's phone"].map(
      (driven) =>
        draw(AgentHead, { agent, driven }).box.querySelector(".terminal-head-driven")?.textContent,
    );
    expect(said).toEqual([undefined, "Driven from Ada's phone"]);
  });
});

describe("AgentWell", () => {
  it("draws its head and its words in the agent's own theme, whatever the page's", () => {
    const well = draw(AgentWell, {
      agent: agentSummary({ state: "lost" }),
      theme: "light",
      terminal: { id: "term_1", generation: 3 },
    }).box.querySelector('[data-terminal="light"]');
    expect([
      well?.querySelector("h1")?.getAttribute("aria-label"),
      well?.querySelector(".agent-well-title")?.textContent,
    ]).toEqual(["agent lark-3, lost", "Lost its terminal."]);
  });

  it("draws no head of its own under a line drawn elsewhere", () => {
    const agent = agentSummary();
    const { box } = draw(AgentWell, { agent, theme: "dark", terminal: null, drivenAt: null });
    expect([box.querySelector("h1"), box.querySelector(".agent-well-title")?.textContent]).toEqual([
      null,
      "No terminal yet.",
    ]);
  });

  it("says so for one that runs but has no terminal yet", () => {
    const { box } = draw(AgentWell, { agent: agentSummary(), theme: "dark", terminal: null });
    expect(box.querySelector(".agent-well-title")?.textContent).toBe("No terminal yet.");
  });

  it("draws a starting agent's terminal, as only there can a dialog holding it be answered", () => {
    // Called, not mounted: a terminal's screen can't open in this environment.
    const { type, props } = AgentWell({
      agent: agentSummary({ state: "starting" }),
      theme: "dark",
      terminal: { id: "term_1", generation: 3 },
    });
    expect([type, props]).toEqual([
      Terminal,
      expect.objectContaining({
        terminalId: "term_1",
        generation: 3,
        kind: "agent",
        label: "agent lark-3",
      }),
    ]);
  });
});
