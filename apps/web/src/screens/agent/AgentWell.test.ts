// @vitest-environment happy-dom
import { type ReactElement, act, createElement } from "react";
import { type Root, createRoot } from "react-dom/client";
import { afterEach, describe, expect, it } from "vitest";
import { AgentHead } from "./AgentHead.tsx";
import { AgentWell } from "./AgentWell.tsx";
import { agentSummary } from "./agent.fixture.ts";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const roots: Root[] = [];
afterEach(() => {
  for (const root of roots.splice(0)) act(() => root.unmount());
});

/** `element` drawn, to look in. */
function drawn(element: ReactElement) {
  const box = document.createElement("div");
  const root = createRoot(box);
  roots.push(root);
  act(() => root.render(element));
  return box;
}

describe("AgentHead", () => {
  it("says the agent's state in words beside its name, as its lamp only draws it", () => {
    const head = drawn(createElement(AgentHead, { agent: agentSummary({ needsYou: true }) }));
    expect(head.querySelector("h1")?.textContent).toBe("lark-3, needs you");
  });

  it("says who drives the terminal only when another view does", () => {
    const agent = agentSummary();
    const said = [null, "Driven from Ada's phone"].map(
      (driven) =>
        drawn(createElement(AgentHead, { agent, driven })).querySelector(".agent-head-driven")
          ?.textContent,
    );
    expect(said).toEqual([undefined, "Driven from Ada's phone"]);
  });
});

describe("AgentWell", () => {
  it("draws its head and its words in the agent's own theme, whatever the page's", () => {
    const well = drawn(
      createElement(AgentWell, { agent: agentSummary({ state: "lost" }), theme: "light" }),
    ).querySelector('[data-terminal="light"]');
    expect([
      well?.querySelector("h1")?.textContent,
      well?.querySelector(".agent-well-title")?.textContent,
    ]).toEqual(["lark-3, lost", "Lost its terminal."]);
  });
});
