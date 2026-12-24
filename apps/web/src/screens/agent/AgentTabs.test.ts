// @vitest-environment happy-dom
import { act, createElement } from "react";
import { type Root, createRoot } from "react-dom/client";
import { afterEach, describe, expect, it } from "vitest";
import { NOW } from "../shells/shells.fixture.ts";
import { agentSummary } from "./agent.fixture.ts";
import { AgentTabs } from "./AgentTabs.tsx";
import { UNSERVED, busyShell, dockedShell } from "./dock.fixture.ts";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const roots: Root[] = [];
afterEach(() => {
  for (const root of roots.splice(0)) act(() => root.unmount());
  document.body.replaceChildren();
});

/** The tabs with `picked`: whether the agent's own terminal is drawn, and what is picked next. */
function tabs(
  picked: string | null,
  shells = [dockedShell("web", UNSERVED)],
  agent = agentSummary(),
) {
  const picks: (string | null)[] = [];
  const opens: (string | null)[] = [];
  const box = document.body.appendChild(document.createElement("div"));
  const root = createRoot(box);
  roots.push(root);
  const props = {
    agent,
    theme: "dark" as const,
    shells,
    unlisted: 0,
    picked,
    onPick: (id: string | null) => picks.push(id),
    onOpen: (id: string | null) => opens.push(id),
    now: NOW,
    closedAt: new Map<string, number>(),
    pending: new Set<string>(),
    onOffer: () => undefined,
    onNew: undefined,
    opening: false,
    terminal: createElement("i", { id: "own" }),
  };
  act(() => root.render(createElement(AgentTabs, props)));
  return { picks, opens, own: box.querySelector("#own") !== null };
}

describe("AgentTabs", () => {
  it("draws the agent's terminal unless a shell it has is picked", () => {
    expect([null, "gone", "web"].map((picked) => tabs(picked).own)).toEqual([true, true, false]);
  });

  it("names a shell by what runs in it, numbering the same program", () => {
    tabs(null, [busyShell("web", "vim"), busyShell("tests", "vim"), dockedShell("logs")]);
    const names = [...document.querySelectorAll("[role=tab] .tab-label")].map((t) => t.textContent);
    expect(names).toEqual(["lark-3", "vim", "vim (2)", "logs"]);
  });

  it("says on the agent's tab what its start is doing", () => {
    const starting = { phase: "installing", doing: "unpacking its server" } as const;
    tabs(null, [], agentSummary({ state: "starting", activity: null, needsYou: false, starting }));
    expect(document.querySelector("[role=tab]")?.textContent).toBe("lark-3, installing");
  });

  it("picks the agent as no shell", () => {
    const { picks, opens } = tabs("web");
    act(() => document.querySelector<HTMLElement>("[role=tab]")?.click());
    expect([picks, opens]).toEqual([[null], [null]]);
  });
});
