import { describe, expect, it } from "vitest";
import { NONE_SEEN, agentBack, seeAgent } from "./last-agent.ts";

/** The agent to go back to after each of `pages` is shown in turn; null is a page of no agent. */
function backs(...pages: (string | null)[]) {
  let seen = NONE_SEEN;
  return pages.map((open) => {
    seen = seeAgent(seen, open);
    return agentBack(seen, open);
  });
}

describe("agentBack", () => {
  it("is the agent shown before the one open, back and forth between two", () => {
    expect(backs("a", "b", "a", "c")).toEqual([null, "a", "b", "a"]);
  });

  it("is the last one shown from a page of no agent, and the one before once it is open again", () => {
    expect(backs(null, "a", null, "a", "b", null, "b")).toEqual([
      null,
      null,
      "a",
      null,
      "a",
      "b",
      "a",
    ]);
  });
});
