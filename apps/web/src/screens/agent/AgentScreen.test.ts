// @vitest-environment happy-dom
import { act, createElement, createRef } from "react";
import { afterEach, describe, expect, it } from "vitest";
import { DetailsContext } from "../../shell/DetailsButton.tsx";
import { mounted } from "../needs-you/needs.fixture.ts";
import { AgentScreen } from "./AgentScreen.tsx";
import { agentBody, wireCard, wireId } from "./agent.fixture.ts";

const { mount, unmount } = mounted();
afterEach(unmount);

const STARTING = wireCard({ state: "starting", terminalId: null, terminalState: null });

function screen() {
  const page = mount();
  page.render(createElement(AgentScreen, { id: wireId("agent", 1), size: "large" }));
  const gone = (reason: "not_found" | "bad_args" | "unavailable") =>
    act(() => page.fake.tell({ type: "gone", sub: 1, gen: page.fake.opened(1).gen, reason }));
  const text = (selector: string) => page.element.querySelector(selector)?.textContent;
  const heading = () => page.element.querySelector("h1")?.getAttribute("aria-label");
  return { ...page, gone, text, heading };
}

describe("AgentScreen", () => {
  it.each(["not_found", "bad_args"] as const)(
    "leads from an address of no agent to Needs you: %s",
    (reason) => {
      const { gone, text, element } = screen();
      gone(reason);
      expect([
        text(".empty-state-title"),
        element.querySelector("a")?.getAttribute("href"),
      ]).toEqual(["There's no such agent.", "/needs-you"]);
    },
  );

  it("keeps the way to the Details of an agent that has gone, where the screen has one", () => {
    const page = mount();
    const value = { open: () => undefined, button: createRef<HTMLButtonElement>() };
    const agent = createElement(AgentScreen, { id: wireId("agent", 1), size: "compact" });
    page.render(createElement(DetailsContext, { value }, agent));
    const { gen } = page.fake.opened(1);
    act(() => page.fake.tell({ type: "gone", sub: 1, gen, reason: "not_found" }));
    expect(page.element.querySelector(".empty-state button")?.textContent).toBe("Details");
  });

  it("says what an open item makes of the agent, and what it waits for", () => {
    const { fake, text, heading } = screen();
    act(() => fake.view(1, agentBody({ card: STARTING, fields: { attentionCount: 1 } })));
    expect([heading(), text(".agent-well-title")]).toEqual([
      "agent lark-3, needs you",
      "Starting.",
    ]);
  });

  it("says what a start installs, and that it can take minutes, in the harness's words", () => {
    const { fake, text, heading } = screen();
    const starting = { phase: "installing", doing: "unpacking its server" } as const;
    act(() => fake.view(1, agentBody({ card: { ...STARTING, starting } })));
    expect([heading(), text(".agent-well-title"), text(".agent-well-next")]).toEqual([
      "agent lark-3, installing",
      "Installing.",
      "First it is unpacking its server. That happens once, and can take a few minutes.",
    ]);
  });

  it("says a launcher's start may need a sign-in, which only its command in a terminal shows", () => {
    const { fake, text, heading } = screen();
    const starting = { phase: "launching", doing: "starting Codex through gateway" } as const;
    act(() => fake.view(1, agentBody({ card: { ...STARTING, starting } })));
    expect([heading(), text(".agent-well-title"), text(".agent-well-next")]).toEqual([
      "agent lark-3, starting",
      "Starting.",
      "It is starting Codex through gateway. If it needs you to sign in, run the launcher's command once in a terminal.",
    ]);
  });

  it("says so for an agent it can't read", () => {
    const { fake, text } = screen();
    const body = agentBody();
    const odd = { ...wireCard(), state: "dreaming" };
    act(() => fake.view(1, { ...body, lists: { ...body.lists, agent: [odd] } }));
    expect(text(".error-state-message")).toBe(
      "This page can't read what the daemon says of this agent.",
    );
  });

  it("keeps the agent drawn under why its view failed", () => {
    const { fake, gone, text, heading } = screen();
    act(() => fake.view(1, agentBody({ card: STARTING })));
    gone("unavailable");
    expect([text(".error-state-message"), heading()]).toEqual([
      "the daemon can't build this view now",
      "agent lark-3, starting",
    ]);
  });
});
