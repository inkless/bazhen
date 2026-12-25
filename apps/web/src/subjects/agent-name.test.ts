// @vitest-environment happy-dom
import { act, createElement } from "react";
import { createRoot } from "react-dom/client";
import { describe, expect, it } from "vitest";
import { AgentLabel, atName, saidAgent } from "./agent-name.tsx";

/** The words of an agent's label a screen reader reads, and those that are seen. */
function heardAndSeen(label: string) {
  const without = (part: string) => {
    const element = document.createElement("div");
    act(() => createRoot(element).render(createElement(AgentLabel, { label })));
    element.querySelector(part)?.remove();
    return element.textContent;
  };
  return [without("[aria-hidden=true]"), without(".visually-hidden")];
}

describe("an agent's name", () => {
  it("is drawn after an @, and read out as an agent's, in text and in a name of its own", () => {
    const label = atName("LK-203");
    expect([label, saidAgent(label), ...heardAndSeen(label)]).toEqual([
      "@LK-203",
      "agent LK-203",
      "agent LK-203",
      "@LK-203",
    ]);
  });

  it("is left as it is where the agent has none, and is called by its project", () => {
    const label = "lark (3f9a2c)";
    expect([atName(""), saidAgent(label), ...heardAndSeen(label)]).toEqual([
      "",
      label,
      label,
      label,
    ]);
  });
});
