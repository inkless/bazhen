// @vitest-environment happy-dom
import { act, createElement } from "react";
import { createRoot } from "react-dom/client";
import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";
import { LEAD, roleDefinition } from "../../subjects/roles.fixture.ts";
import { AgentLine, type AgentLineProps } from "./AgentLine.tsx";
import { fleetLine } from "./fleet.fixture.ts";
import type { FleetLine } from "./line.ts";

const draw = (line: FleetLine, current = false) =>
  renderToStaticMarkup(createElement(AgentLine, { line, delta: "12s", current }));

const attribute = (markup: string, name: string) =>
  new RegExp(`<button [^>]*${name}="([^"]*)"`).exec(markup)?.[1];

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

/** The line's button's label, which is its accessible name, and the text it shows. */
function named(line: FleetLine) {
  const container = document.createElement("div");
  const root = createRoot(container);
  act(() => root.render(createElement(AgentLine, { line, delta: "12s" })));
  const button = container.querySelector("button");
  const said = [button?.getAttribute("aria-label"), button?.textContent];
  act(() => root.unmount());
  return said;
}

/** What each of `parts` of a line says: its title and what its foot says after its state, unless given. */
function texts(props: AgentLineProps, parts = [".agent-line-title", ".agent-line-sub"]) {
  const container = document.createElement("div");
  const root = createRoot(container);
  act(() => root.render(createElement(AgentLine, props)));
  const said = parts.map((part) => container.querySelector(part)?.textContent);
  act(() => root.unmount());
  return said;
}

describe("AgentLine", () => {
  it("is named by the agent's own name after an @, read out as an agent's, or its label with none", () => {
    const nameless = fleetLine("a", { name: "", label: "lark (3f9a2c)" });
    expect([named(fleetLine("LK-214")), named(nameless)]).toEqual([
      ["agent LK-214, working", "@LK-214"],
      ["lark (3f9a2c), working", "lark (3f9a2c)"],
    ]);
  });

  it("is described by its role, its headline, its model, then its context in words", () => {
    const markup = draw(fleetLine("lark-3", { contextUsedPercent: 41.4 }));
    const [role, headline, model, context] = String(attribute(markup, "aria-describedby")).split(
      " ",
    );
    expect(markup).toContain(`id="${role}">Worker<`);
    expect(markup).toContain(`id="${headline}">Writing the merge step`);
    expect(markup).toContain(`id="${model}">Opus 5.6<`);
    expect(markup).toContain(`<span hidden="" id="${context}">Context 41% used</span>`);
  });

  it("has no description, and draws none of it, with no role, no headline and no context", () => {
    const bare = { labels: {}, headline: null, model: null, contextUsedPercent: null };
    const markup = draw(fleetLine("lark-3", bare));
    expect([
      attribute(markup, "aria-describedby"),
      markup.includes("agent-line-headline"),
      markup.includes("agent-line-figures"),
    ]).toEqual([undefined, false, false]);
  });

  it("says its model beside its percent, and either alone where the other isn't known", () => {
    const figures = [{}, { model: null }, { contextUsedPercent: null }].map((over) =>
      texts({ line: fleetLine("a", over), delta: "12s" }, [".agent-line-model", ".meter-figure"]),
    );
    expect(figures).toEqual([
      ["Opus 5.6", "41%"],
      [undefined, "41%"],
      ["Opus 5.6", undefined],
    ]);
  });

  it("says its project and its role under its name, and only what it has", () => {
    const line = fleetLine("lark-3", { labels: { role: "lead" } });
    const plain = fleetLine("lark-3", { labels: {} });
    expect(
      [{ line }, { line: plain }, { line, project: "lark" }, { line: plain, project: "lark" }].map(
        (props) => texts({ ...props, delta: "12s" }),
      ),
    ).toEqual([
      ["@lark-3", "Lead"],
      ["@lark-3", undefined],
      ["@lark-3", "lark · Lead"],
      ["@lark-3", "lark"],
    ]);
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
