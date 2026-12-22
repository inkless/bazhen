// @vitest-environment happy-dom
import { afterEach, describe, expect, it } from "vitest";
import { AgentHead } from "./AgentHead.tsx";
import { AgentWell } from "./AgentWell.tsx";
import { agentSummary } from "./agent.fixture.ts";
import { clear, draw } from "./page.fixture.ts";

afterEach(clear);

describe("AgentHead", () => {
  it("says the agent's state in words beside its name, as its lamp only draws it", () => {
    const head = draw(AgentHead, { agent: agentSummary({ needsYou: true }) }).box;
    expect(head.querySelector("h1")?.textContent).toBe("lark-3, needs you");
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
    }).box.querySelector('[data-terminal="light"]');
    expect([
      well?.querySelector("h1")?.textContent,
      well?.querySelector(".agent-well-title")?.textContent,
    ]).toEqual(["lark-3, lost", "Lost its terminal."]);
  });
});
