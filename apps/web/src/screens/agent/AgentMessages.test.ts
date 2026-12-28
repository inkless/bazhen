// @vitest-environment happy-dom
import { createElement } from "react";
import { afterEach, describe, expect, it } from "vitest";
import { mounted } from "../needs-you/needs.fixture.ts";
import { settle } from "../tasks/forms.fixture.ts";
import { AgentMessages } from "./AgentMessages.tsx";
import { AWAY_MESSAGES, EVERY_MESSAGE, MESSAGES, NOW, WHOLE, mailOf } from "./agent.fixture.ts";
import { clear, draw, press } from "./page.fixture.ts";

const { mount, unmount } = mounted();
afterEach(() => {
  unmount();
  clear();
});

/** The first of `MESSAGES` opened, its text answered with what `answer` gives, and what was asked. */
async function openedObserved(answer: () => unknown) {
  const page = mount(answer);
  page.render(createElement(AgentMessages, { ...mailOf(MESSAGES.slice(0, 1)), now: NOW }));
  const asked = () => page.fake.sent.flatMap((s) => (s.type === "get" ? [s.path] : []));
  press("Agent messages");
  const before = asked().length;
  press("From agent @lark-lead");
  await settle();
  const said = [...page.element.querySelectorAll(".agent-message-whole p")].map(
    (p) => p.textContent,
  );
  return { asked: asked(), before, said };
}

const SUMMARY = "Take the cursor bug next; the plan is signed off.";

const linkTexts = () => [...document.querySelectorAll("a")].map((a) => a.textContent);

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
        ["From agent @lark-lead30sSendMessage", "To agent @lark-rev10mSendMessageNot accepted"],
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
    ).toEqual([
      ["From agent @lark-lead", "SendMessage"],
      ["To agent @lark-rev", "SendMessage", "Not accepted"],
    ]);
  });

  it("says who each message is with, and which may not have got there", () => {
    const { box } = draw(AgentMessages, { ...mailOf(EVERY_MESSAGE), now: NOW });
    press("Agent messages");
    expect(
      [...box.querySelectorAll(".agent-message-head")].map((head) => head.textContent),
    ).toEqual([
      "From agent @lark-lead10sWaiting",
      "From you20sNeeds you",
      "From Bazhen25s",
      "From agent @lark-lead30sSendMessage",
      "To agent @lark-rev10mSendMessageNot accepted",
      "To agent @lark-old (3f9a2c)1hNot delivered",
      "Note to itself2h",
    ]);
  });

  it("says on which computer the other agent is and where a message to it stands, with no link", () => {
    const { box } = draw(AgentMessages, { ...mailOf(AWAY_MESSAGES), now: NOW });
    press("Agent messages");
    const heads = [...box.querySelectorAll(".agent-message-head")].map((head) => head.textContent);
    press("To agent @fix-logn on mac");
    expect([heads, box.querySelector(".agent-note:last-child")?.textContent, linkTexts()]).toEqual([
      [
        "To agent @fix-login on mac12sWaits here",
        "To agent @fix-login on mac1mArrived, not read yet",
        "From agent @fix-login on mac5m",
        "To agent @fix-logn on mac7mNot delivered",
      ],
      "No open agent there goes by that name.",
      [],
    ]);
  });

  it("opens a message in place to all it says, and folds it again to its line", () => {
    const { box } = draw(AgentMessages, { ...mailOf(EVERY_MESSAGE), now: NOW });
    press("Agent messages");
    const seen = () => {
      const first = box.querySelector(".agent-messages-body li");
      return [
        first?.querySelector("button")?.getAttribute("aria-expanded"),
        first?.querySelector(".agent-message-text")?.textContent,
        first?.querySelector(".agent-message-whole")?.textContent,
      ];
    };
    const line = `${WHOLE.split("\n", 1)[0]} …`;
    const all = [seen()];
    press("From agent @lark-lead");
    all.push(seen());
    press("From agent @lark-lead");
    all.push(seen());
    expect(all).toEqual([
      ["false", line, undefined],
      ["true", undefined, WHOLE],
      ["false", line, undefined],
    ]);
  });

  it("asks for all of a SendMessage message only once it is opened, and heads it with its summary", async () => {
    const { asked, before, said } = await openedObserved(() => ({
      text: "Two\nlines",
      cut: false,
    }));
    expect([before, asked, said]).toEqual([
      0,
      ["/v1/observed-messages/obs_2"],
      [SUMMARY, "Two\nlines"],
    ]);
  });

  it("says no summary twice where the text starts with it, and says where its end is missing", async () => {
    const text = `${SUMMARY}\nThen rest.`;
    const { said } = await openedObserved(() => ({ text, cut: true }));
    expect(said).toEqual([text, "The end is missing: it was longer than Bazhen keeps."]);
  });

  it("keeps the summary of a SendMessage message while the rest is read, and says why it can't be", async () => {
    const reading = await openedObserved(() => new Promise(() => undefined));
    unmount();
    const failed = await openedObserved(() =>
      Promise.reject(Object.assign(new Error(), { problem: { message: "no answer" } })),
    );
    expect([reading.said, failed.said]).toEqual([
      [SUMMARY, "Reading all of it…"],
      [SUMMARY, "Couldn't read all of it: no answer"],
    ]);
  });

  it("makes each address in an opened message a link, but for one its end may be missing from", async () => {
    const text = "See https://a.example/x. Then https://b.example/y";
    await openedObserved(() => ({ text, cut: false }));
    const whole = linkTexts();
    unmount();
    await openedObserved(() => ({ text, cut: true }));
    expect([whole, linkTexts()]).toEqual([
      ["https://a.example/x", "https://b.example/y"],
      ["https://a.example/x"],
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
      "Reading them…",
    ]);
  });

  it("never says there are none when some couldn't be read, but why they couldn't", () => {
    const { box } = draw(AgentMessages, { ...mailOf([], { unread: "no answer" }), now: NOW });
    const folded = box.textContent;
    press("Agent messages");
    expect([folded, [...box.querySelectorAll("p")].slice(1).map((p) => p.textContent)]).toEqual([
      "Agent messages ",
      ["Couldn't read the latest messages: no answer"],
    ]);
  });

  it("says there are at least so many where the latest couldn't be read", () => {
    const mail = mailOf(MESSAGES, { unread: "no answer" });
    const { box } = draw(AgentMessages, { ...mail, now: NOW });
    expect(box.textContent).toBe("Agent messages 2+ · last 30s");
  });

  it("says how many it shows of all there are, and asks for older ones only when pressed", () => {
    let asked = 0;
    const onOlder = () => {
      asked += 1;
    };
    const said = (["idle", "reading", { why: "no answer" }, "none"] as const).map((older) => {
      clear();
      const mail = mailOf(MESSAGES, { count: 14, older, onOlder });
      const { box } = draw(AgentMessages, { ...mail, now: NOW });
      press("Agent messages");
      const end = box.querySelector(".agent-messages-older");
      return [end?.querySelector("span")?.textContent, end?.querySelector("button")?.textContent];
    });
    const before = asked;
    const mail = mailOf(MESSAGES, { count: 14, older: "idle", onOlder });
    clear();
    draw(AgentMessages, { ...mail, now: NOW });
    press("Agent messages");
    press("Show more");
    expect([said, before, asked]).toEqual([
      [
        ["The newest 2 of 14.", "Show more"],
        ["The newest 2 of 14.", "Reading…"],
        ["Couldn't read older ones: no answer.", "Show more"],
        [undefined, undefined],
      ],
      0,
      1,
    ]);
  });

  it("draws all of an opened message as the text it is, never as markup", () => {
    const text = '<b onclick="alert(1)">x</b>\n**bold**';
    const { box } = draw(AgentMessages, {
      ...mailOf(EVERY_MESSAGE.slice(0, 1).map((message) => ({ ...message, text }))),
      now: NOW,
    });
    press("Agent messages");
    press("From agent @lark-lead");
    const words = box.querySelector(".agent-message-words");
    expect([words?.textContent, words?.childElementCount]).toEqual([text, 0]);
  });
});
