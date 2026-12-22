// @vitest-environment happy-dom
import { afterEach, describe, expect, it } from "vitest";
import { AgentMessages } from "./AgentMessages.tsx";
import { MESSAGES, NOW } from "./agent.fixture.ts";
import { clear, draw, press } from "./page.fixture.ts";

afterEach(clear);

describe("AgentMessages", () => {
  it("counts them all while folded, and lists the latest once opened", () => {
    const { box } = draw(AgentMessages, { messages: MESSAGES, count: 14, now: NOW });
    const shown = () => [
      box.querySelector(".agent-messages-toggle")?.textContent,
      [...box.querySelectorAll(".agent-message-head")].map((head) => head.textContent),
    ];
    const seen = [shown()];
    press("Agent messages");
    seen.push(shown());
    expect(seen).toEqual([
      ["Agent messages 14 · last 30s", []],
      ["Agent messages 14 · last 30s", ["From lark-lead30s", "To lark-rev10mNot accepted"]],
    ]);
  });

  it("counts what it can't list, and says no time it can't read", () => {
    const undated = MESSAGES.map((message) => ({ ...message, at: "soon" }));
    const said = [[], undated].map(
      (messages) =>
        draw(AgentMessages, { messages, count: 14, now: NOW }).box.querySelector(
          ".agent-messages-toggle",
        )?.textContent,
    );
    expect(said).toEqual(["Agent messages 14", "Agent messages 14"]);
  });

  it("draws nothing where a message's time can't be read", () => {
    const { box } = draw(AgentMessages, {
      messages: MESSAGES.map((message) => ({ ...message, at: "soon" })),
      count: 2,
      now: NOW,
    });
    press("Agent messages");
    expect(
      [...box.querySelectorAll(".agent-message-head")].map((head) =>
        [...head.children].map((part) => part.textContent),
      ),
    ).toEqual([["From lark-lead"], ["To lark-rev", "Not accepted"]]);
  });
});
