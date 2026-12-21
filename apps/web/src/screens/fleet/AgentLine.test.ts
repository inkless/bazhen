// @vitest-environment happy-dom
import { act, createElement } from "react";
import { createRoot } from "react-dom/client";
import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";
import { AgentLine } from "./AgentLine.tsx";
import { NOW, ago, fleetLine } from "./fleet.fixture.ts";
import type { FleetLine } from "./line.ts";

const draw = (line: FleetLine, current = false) =>
  renderToStaticMarkup(createElement(AgentLine, { line, now: NOW, current }));

const attribute = (markup: string, name: string) =>
  new RegExp(`<button [^>]*${name}="([^"]*)"`).exec(markup)?.[1];

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

/** The line's button's accessible name: its `aria-label`, which outranks its text, or its text. */
function named(line: FleetLine) {
  const container = document.createElement("div");
  const root = createRoot(container);
  act(() => root.render(createElement(AgentLine, { line, now: NOW })));
  const button = container.querySelector("button");
  const name = button?.getAttribute("aria-label") ?? button?.textContent;
  act(() => root.unmount());
  return name;
}

const delta = (line: FleetLine) => /class="agent-line-delta">([^<]*)</.exec(draw(line))?.[1];

describe("AgentLine", () => {
  it("is named by the task it shows, then the agent and the word its lamp says", () => {
    expect(named(fleetLine("lark-3"))).toBe(
      "Sync conflicts resolve without a reload, lark-3, working",
    );
  });

  it("is named by the agent and the word alone when the work layer gives it no task", () => {
    expect(named(fleetLine("lark-3", { taskTitle: undefined }))).toBe("lark-3, working");
  });

  it("is described by its headline, then its context in words", () => {
    const markup = draw(fleetLine("lark-3", { contextUsedPercent: 41.4 }));
    const [headline, context] = String(attribute(markup, "aria-describedby")).split(" ");
    expect(markup).toContain(`id="${headline}">Writing the merge step`);
    expect(markup).toContain(`<span hidden="" id="${context}">Context 41% used</span>`);
  });

  it("has no description and draws neither when it has no headline and no context", () => {
    const markup = draw(fleetLine("lark-3", { headline: null, contextUsedPercent: null }));
    expect([
      attribute(markup, "aria-describedby"),
      markup.includes("agent-line-headline"),
      markup.includes('role="meter"'),
    ]).toEqual([undefined, false, false]);
  });

  it("counts Δ from the later of its headline and its lamp's last change", () => {
    expect([
      delta(fleetLine("a", { headline: { text: "x", at: ago(12) }, stateChangedAt: ago(240) })),
      delta(fleetLine("b", { headline: { text: "x", at: ago(600) }, stateChangedAt: ago(240) })),
    ]).toEqual(["12s", "4m"]);
  });

  it("titles a line with no task by the agent's name, and repeats it nowhere", () => {
    const markup = draw(fleetLine("lark-3", { taskTitle: undefined, role: "lead" }));
    expect(markup).toContain('class="agent-line-title">lark-3<');
    expect(markup).toContain('class="agent-line-sub">Lead<');
  });

  it("names the agent and its role under its task, but no worker's", () => {
    expect([
      /class="agent-line-sub">([^<]*)</.exec(draw(fleetLine("lark-3", { role: "reviewer" })))?.[1],
      /class="agent-line-sub">([^<]*)</.exec(draw(fleetLine("lark-3")))?.[1],
    ]).toEqual(["lark-3 · Reviewer", "lark-3"]);
  });

  it("is the current page only when it is the open agent", () => {
    expect([
      attribute(draw(fleetLine("a"), true), "aria-current"),
      attribute(draw(fleetLine("a")), "aria-current"),
    ]).toEqual(["page", undefined]);
  });

  it("is marked ended once closed or failed to start, and not before", () => {
    expect(
      (["closed", "failed", "exited", "running"] as const).map((state) =>
        draw(fleetLine("a", { state })).includes("data-ended"),
      ),
    ).toEqual([true, true, false, false]);
  });
});
