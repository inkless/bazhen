// @vitest-environment happy-dom
import { afterEach, describe, expect, it } from "vitest";
import { AgentMessages } from "./AgentMessages.tsx";
import { EVERY_MESSAGE, MESSAGES, NOW, mailOf } from "./agent.fixture.ts";
import { clear, draw, press } from "./page.fixture.ts";

afterEach(clear);

describe("AgentMessages", () => {
  it("counts them all while folded, and lists the latest once opened", () => {
    const { box } = draw(AgentMessages, { ...mailOf(MESSAGES, { count: 14 }), now: NOW });
    const shown = () => [
      box.querySelector(".agent-messages-toggle")?.textContent,
      [...box.querySelectorAll(".agent-message-head")].map((head) => head.textContent),
    ];
    const seen = [shown()];
    press("Agent messages");
    seen.push(shown());
    expect(seen).toEqual([
      ["Agent messages 14 · last 30s", []],
      [
        "Agent messages 14 · last 30s",
        ["From agent @lark-lead30s", "To agent @lark-rev10mNot accepted"],
      ],
    ]);
  });

  it("counts what it can't list, and says no time it can't read", () => {
    const undated = MESSAGES.map((message) => ({ ...message, at: "soon" }));
    const said = [[], undated].map(
      (messages) =>
        draw(AgentMessages, { ...mailOf(messages, { count: 14 }), now: NOW }).box.querySelector(
          ".agent-messages-toggle",
        )?.textContent,
    );
    expect(said).toEqual(["Agent messages 14", "Agent messages 14"]);
  });

  it("draws nothing where a message's time can't be read", () => {
    const { box } = draw(AgentMessages, {
      ...mailOf(MESSAGES.map((message) => ({ ...message, at: "soon" }))),
      now: NOW,
    });
    press("Agent messages");
    expect(
      [...box.querySelectorAll(".agent-message-head")].map((head) =>
        [...head.children].map((part) => part.textContent),
      ),
    ).toEqual([["From agent @lark-lead"], ["To agent @lark-rev", "Not accepted"]]);
  });

  it("says who each message is with, and which may not have got there", () => {
    const { box } = draw(AgentMessages, { ...mailOf(EVERY_MESSAGE), now: NOW });
    press("Agent messages");
    expect(
      [...box.querySelectorAll(".agent-message-head")].map((head) => head.textContent),
    ).toEqual([
      "From agent @lark-lead10sWaiting",
      "From you20s",
      "From Bazhen1m",
      "From agent @lark-lead30s",
      "To agent @lark-rev10mNot accepted",
      "To agent @lark-old (3f9a2c)1hNot delivered",
      "Note to itself2h",
    ]);
  });

  it("draws a message as the text it is, never as markup", () => {
    const summary = '<img src="x" onerror="alert(1)"> **bold** [a](https://example.com)';
    const { box } = draw(AgentMessages, {
      ...mailOf(MESSAGES.slice(0, 1).map((message) => ({ ...message, summary }))),
      now: NOW,
    });
    press("Agent messages");
    const text = box.querySelector(".agent-message-text");
    expect([text?.textContent, text?.childElementCount]).toEqual([summary, 0]);
  });

  it("counts none while they are read, and says so only once opened", () => {
    const { box } = draw(AgentMessages, { ...mailOf([], { isReading: true }), now: NOW });
    const folded = box.textContent;
    press("Agent messages");
    expect([folded, box.querySelector("p:last-child")?.textContent]).toEqual([
      "Agent messages ",
      "Reading those sent through Bazhen…",
    ]);
  });

  it("never says there are none when some couldn't be read, but why they couldn't", () => {
    const { box } = draw(AgentMessages, { ...mailOf([], { unread: "no answer" }), now: NOW });
    const folded = box.textContent;
    press("Agent messages");
    expect([folded, [...box.querySelectorAll("p")].slice(1).map((p) => p.textContent)]).toEqual([
      "Agent messages ",
      ["Couldn't read the latest messages sent through Bazhen: no answer"],
    ]);
  });

  it("says there are at least so many where there may be more, or some couldn't be read", () => {
    const said = [{ count: 200, isMore: true }, { unread: "no answer" }].map(
      (over) => draw(AgentMessages, { ...mailOf(MESSAGES, over), now: NOW }).box.textContent,
    );
    expect(said).toEqual(["Agent messages 200+ · last 30s", "Agent messages 2+ · last 30s"]);
  });

  it("never says there are none where older ones may be", () => {
    const { box } = draw(AgentMessages, { ...mailOf([], { isMore: true }), now: NOW });
    const folded = box.textContent;
    press("Agent messages");
    expect([folded, box.querySelector("p:last-child")?.textContent]).toEqual([
      "Agent messages ",
      "None among its latest messages.",
    ]);
  });
});
