// @vitest-environment happy-dom
import { afterEach, describe, expect, it } from "vitest";
import { AgentFacts } from "./AgentFacts.tsx";
import { agentDetails } from "./agent.fixture.ts";
import { clear, draw } from "./page.fixture.ts";

afterEach(clear);

/** The name of each fact drawn. */
const facts = (box: HTMLElement) => [...box.querySelectorAll("dt")].map((dt) => dt.textContent);

describe("AgentFacts", () => {
  it("leaves out what the agent hasn't reported, rather than drawing it as nothing", () => {
    const { box } = draw(
      AgentFacts,
      agentDetails({ agent: { model: null, contextUsedPercent: null, lastStartedAt: null } }),
    );
    expect(facts(box)).toEqual(["Name", "Harness", "Role", "Started by", "Directory"]);
  });

  it("names an agent's launcher before its harness, whose memory isn't reported through one", () => {
    const agent = { launcher: "claude-gateway", model: "some-model", contextUsedPercent: null };
    const { box } = draw(AgentFacts, agentDetails({ agent }));
    const said = [...box.querySelectorAll("dd")].map((dd) => dd.textContent);
    expect([facts(box).slice(1, 5), said[1], said[4]]).toEqual([
      ["Harness", "Role", "Started by", "Context"],
      "claude-gateway · Claude Code · some-model",
      "Not reported through a launcher",
    ]);
  });

  it("links to the agent that started it, and says You for one the person did", () => {
    const by = agentDetails();
    const { box, again } = draw(AgentFacts, by);
    const said = [box.querySelector("dd a")?.getAttribute("href")];
    again(agentDetails({ agent: { startedBy: null } }));
    said.push([...box.querySelectorAll("dd")].find((dd) => dd.textContent === "You")?.textContent);
    expect(said).toEqual(["/agents/agent_lead", "You"]);
  });
});
