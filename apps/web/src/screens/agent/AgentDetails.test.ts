// @vitest-environment happy-dom
import { afterEach, describe, expect, it } from "vitest";
import { AgentDetails } from "./AgentDetails.tsx";
import { MESSAGES, agentDetails, mailOf } from "./agent.fixture.ts";
import { clear, draw } from "./page.fixture.ts";

afterEach(clear);

describe("AgentDetails", () => {
  it("counts every message there is, not only the latest it was given", () => {
    const { box } = draw(AgentDetails, agentDetails({ mail: mailOf(MESSAGES, { count: 14 }) }));
    expect(box.querySelector(".agent-messages-toggle")?.textContent).toBe(
      "Agent messages 14 · last 30s",
    );
  });
});
