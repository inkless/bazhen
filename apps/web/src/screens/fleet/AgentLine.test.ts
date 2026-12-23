// @vitest-environment happy-dom
import { act, createElement } from "react";
import { createRoot } from "react-dom/client";
import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";
import { AgentLine } from "./AgentLine.tsx";
import { TASK, fleetLine } from "./fleet.fixture.ts";
import type { FleetLine } from "./line.ts";

const draw = (line: FleetLine, current = false) =>
  renderToStaticMarkup(createElement(AgentLine, { line, taskTitle: TASK, delta: "12s", current }));

const attribute = (markup: string, name: string) =>
  new RegExp(`<button [^>]*${name}="([^"]*)"`).exec(markup)?.[1];

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

/** The line's button's label, which is its accessible name, and the text it shows. */
function named(line: FleetLine, taskTitle?: string) {
  const container = document.createElement("div");
  const root = createRoot(container);
  act(() => root.render(createElement(AgentLine, { line, taskTitle, delta: "12s" })));
  const button = container.querySelector("button");
  const said = [button?.getAttribute("aria-label"), button?.textContent];
  act(() => root.unmount());
  return said;
}

describe("AgentLine", () => {
  it("is named by the task it shows, then the agent and the word its lamp says", () => {
    const [label, shown] = named(fleetLine("lark-3"), TASK);
    expect([label, shown]).toEqual([`${TASK}, lark-3, working`, TASK]);
    expect(label?.startsWith(String(shown))).toBe(true);
  });

  it("is named by the agent and the word alone when the work layer gives it no task", () => {
    const [label, shown] = named(fleetLine("lark-3"));
    expect([label, shown]).toEqual(["lark-3, working", "lark-3"]);
    expect(label?.startsWith(String(shown))).toBe(true);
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

  it("titles a line with no task by the agent's name, and repeats it nowhere", () => {
    const markup = renderToStaticMarkup(
      createElement(AgentLine, {
        line: fleetLine("lark-3", { labels: { role: "lead" } }),
        delta: "12s",
      }),
    );
    expect(markup).toContain('class="agent-line-title">lark-3<');
    expect(markup).toContain('class="agent-line-sub">Lead<');
  });

  it("names the agent and its role under its task, but no worker's", () => {
    expect([
      /class="agent-line-sub">([^<]*)</.exec(
        draw(fleetLine("lark-3", { labels: { role: "reviewer" } })),
      )?.[1],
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
