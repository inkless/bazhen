// @vitest-environment happy-dom
import { act, createElement } from "react";
import { createRoot } from "react-dom/client";
import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";
import { LEAD, roleDefinition } from "../../subjects/roles.fixture.ts";
import { AgentLine, type AgentLineProps } from "./AgentLine.tsx";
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

/** The title a line shows, and what its foot says after its state. */
function texts(props: AgentLineProps) {
  const container = document.createElement("div");
  const root = createRoot(container);
  act(() => root.render(createElement(AgentLine, props)));
  const said = [".agent-line-title", ".agent-line-sub"].map(
    (part) => container.querySelector(part)?.textContent,
  );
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

  it("is described by its role, then its headline, then its context in words", () => {
    const markup = draw(fleetLine("lark-3", { contextUsedPercent: 41.4 }));
    const [role, headline, context] = String(attribute(markup, "aria-describedby")).split(" ");
    expect(markup).toContain(`id="${role}">Worker<`);
    expect(markup).toContain(`id="${headline}">Writing the merge step`);
    expect(markup).toContain(`<span hidden="" id="${context}">Context 41% used</span>`);
  });

  it("has no description, and draws none of it, with no role, no headline and no context", () => {
    const bare = { labels: {}, headline: null, contextUsedPercent: null };
    const markup = draw(fleetLine("lark-3", bare));
    expect([
      attribute(markup, "aria-describedby"),
      markup.includes("agent-line-headline"),
      markup.includes('role="meter"'),
    ]).toEqual([undefined, false, false]);
  });

  it("titles a line with no task by the agent's name, and repeats it nowhere", () => {
    const line = fleetLine("lark-3", { labels: { role: "lead" } });
    const [title, foot] = texts({ line, delta: "12s" });
    expect([title, foot]).toEqual(["lark-3", "Lead"]);
  });

  it("names the agent, its project and its role under its task, and only what it has", () => {
    const shared = { taskTitle: TASK, delta: "12s" };
    const line = fleetLine("lark-3", { labels: { role: "worker" } });
    const plain = fleetLine("lark-3", { labels: {} });
    expect(
      [
        { ...shared, line },
        { ...shared, line: plain },
        { ...shared, line, project: "lark-3" },
        { ...shared, line: plain, project: "lark-3" },
      ].map((props) => texts(props)[1]),
    ).toEqual(["lark-3 · Worker", "lark-3", "lark-3 · lark-3 · Worker", "lark-3 · lark-3"]);
  });

  it("draws the icon of the role's file in its color, hidden from a screen reader", () => {
    const markup = renderToStaticMarkup(
      createElement(AgentLine, { line: fleetLine("a"), role: LEAD, delta: "12s" }),
    );
    expect(markup).toMatch(
      /<span class="role-icon" data-color="purple"><svg aria-hidden="true" [^>]*>.*?<button/,
    );
  });

  it("draws no icon it doesn't know, and one it knows in the text's color for a color it doesn't", () => {
    const [unknown, uncolored] = ["rocket", "flag"].map((icon) => {
      const role = roleDefinition("qa", { icon, color: "teal" });
      return renderToStaticMarkup(
        createElement(AgentLine, { line: fleetLine("a"), role, delta: "12s" }),
      );
    });
    expect(unknown).not.toContain("<svg");
    expect(uncolored).toContain('<span class="role-icon"><svg');
  });

  it("draws an icon by the file and by no role's name, and none for a role that is gone", () => {
    const icons = ["lead", "worker", "reviewer", "coordinator"].flatMap((key) => {
      const line = fleetLine("a", { labels: { role: key } });
      const roles = [undefined, roleDefinition(key), roleDefinition(key, { icon: "eye" })];
      return roles.map((role) =>
        renderToStaticMarkup(createElement(AgentLine, { line, role, delta: "12s" })).includes(
          "role-icon",
        ),
      );
    });
    expect(icons).toEqual(Array.from({ length: 4 }, () => [false, false, true]).flat());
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
