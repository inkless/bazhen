// @vitest-environment happy-dom
import { createElement } from "react";
import { flushSync } from "react-dom";
import { createRoot } from "react-dom/client";
import { describe, expect, it } from "vitest";
import { Fates } from "./Fates.tsx";

const of = (agent: string) => ({ attentionId: `q-${agent}`, agentId: agent, answered: [] });
const ALL = ["ann", "bo", "cy", "di"].map(of);

const labelOf = (agent: string) => `@${agent}`;

/** What is said where the first `closing` of `count` questions close, with the answers sent to `to`. */
const said = (count: number, closing: number, to: string | null) => {
  const asked = ALL.slice(0, count);
  const drawn = createElement(Fates, { asked, closing: asked.slice(0, closing), to, labelOf });
  const element = document.createElement("div");
  flushSync(() => createRoot(element).render(drawn));
  for (const hidden of element.querySelectorAll(".visually-hidden")) hidden.remove();
  return [...element.querySelectorAll("p")].map((one) => one.textContent);
};

describe("Fates", () => {
  it("says of one question that it closes, and that its agent is told where others got the answers", () => {
    expect([said(1, 1, "ann"), said(1, 1, "bo")]).toEqual([
      ["This closes @ann's question in Needs you."],
      ["This closes @ann's question in Needs you, and tells it that you answered."],
    ]);
  });

  it("says once of several that they close, the receiver's first, and who is told", () => {
    expect([said(2, 2, "bo"), said(2, 2, "di"), said(3, 3, "cy"), said(3, 3, "di")].flat()).toEqual(
      [
        "This closes the questions of @bo and @ann in Needs you, and tells @ann that you answered.",
        "This closes the questions of @ann and @bo in Needs you, and tells both that you answered.",
        "This closes the questions of @cy and 2 others in Needs you, and tells the others that you answered.",
        "This closes the questions of @ann and 2 others in Needs you, and tells them that you answered.",
      ],
    );
  });

  it("says which stay", () => {
    expect([said(1, 0, "ann"), said(3, 1, "ann")]).toEqual([
      ["@ann's question stays in Needs you until the rest is answered."],
      [
        "The questions of @bo and @cy stay in Needs you until the rest is answered.",
        "This closes @ann's question in Needs you.",
      ],
    ]);
  });
});
