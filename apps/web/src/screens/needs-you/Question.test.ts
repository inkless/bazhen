// @vitest-environment happy-dom
import type { AskedQuestion } from "@bazhen/protocol/web";
import { act, createElement } from "react";
import { createRoot } from "react-dom/client";
import { expect, it } from "vitest";
import { Question } from "./Question.tsx";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

/** The part of a card that `ask` is answered in, alone or as one of `several`. */
function drawn(ask: AskedQuestion | undefined, several = false) {
  const element = document.createElement("div");
  const wrote: string[] = [];
  const part = createElement(Question, {
    ask,
    at: 1,
    several,
    name: "The card's question",
    answered: { text: "", picks: [] },
    label: "Your answer",
    maxLength: 100,
    boxed: true,
    isDisabled: false,
    isFixed: false,
    onPick: (picks) => wrote.push(...picks),
    onWrite: (words) => wrote.push(words),
  });
  act(() => createRoot(element).render(part));
  return {
    list: element.querySelector(".need-choices")?.getAttribute("aria-label"),
    box: element.querySelector("textarea")?.closest("label, div")?.textContent,
    group: element.querySelector("[data-question]")?.getAttribute("aria-label"),
  };
}

const YES = { label: "Yes", why: null, recommended: false };

it("is a list named by the card's question, with a box for more, where the card asks one thing", () => {
  expect(drawn({ question: null, options: [YES], many: false })).toEqual({
    list: "The card's question",
    box: expect.stringContaining("Add to it"),
    group: undefined,
  });
});

it("is a box alone where nothing is offered, and no box where only what is offered is taken", () => {
  expect([
    drawn({ question: null, options: [], many: false }),
    drawn(undefined).box,
    drawn({ question: null, options: [YES], many: false, picksOnly: true }).box,
  ]).toEqual([
    { list: undefined, box: expect.stringContaining("Your answer"), group: undefined },
    expect.stringContaining("Your answer"),
    undefined,
  ]);
});

it("is named by the first line of what it asks, as one of several", () => {
  const ask = { question: "Where?\nIn the new files.", options: [YES], many: false };
  expect(drawn(ask, true)).toMatchObject({ list: "Where?", group: "Where?" });
});
