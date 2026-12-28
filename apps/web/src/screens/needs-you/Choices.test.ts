// @vitest-environment happy-dom
import type { AskedQuestion } from "@bazhen/protocol/web";
import { act, createElement } from "react";
import { createRoot } from "react-dom/client";
import { expect, it } from "vitest";
import { Choices } from "./Choices.tsx";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const ASK: AskedQuestion = {
  question: null,
  options: [
    { label: "Tabs", why: "<b>as</b> now", recommended: true },
    { label: "Spaces", why: null, recommended: false },
  ],
  many: false,
};

/** The list `ask` is drawn as with `picks` picked, and what is picked in it since. */
function drawn(ask: AskedQuestion, picks: readonly string[], isDisabled = false) {
  const element = document.createElement("div");
  const onPick: (readonly string[])[] = [];
  const list = createElement(Choices, {
    ask,
    name: "Tabs or spaces?",
    picks,
    isDisabled,
    onPick: (next) => onPick.push(next),
  });
  act(() => createRoot(element).render(list));
  const inputs = [...element.querySelectorAll("input")];
  return { element, inputs, onPick, press: (at: number) => act(() => inputs[at]?.click()) };
}

it("draws each answer as it was written, with what it means and which is recommended", () => {
  const { element, inputs } = drawn(ASK, ["Spaces"]);
  expect([...element.querySelectorAll("label")].map((label) => label.textContent)).toEqual([
    "TabsRecommended<b>as</b> now",
    "Spaces",
  ]);
  expect(inputs.map(({ type, checked }) => [type, checked])).toEqual([
    ["radio", false],
    ["radio", true],
  ]);
  expect(element.querySelector("[role=radiogroup]")?.getAttribute("aria-label")).toBe(
    "Tabs or spaces?",
  );
});

it("picks one in place of another, or one more where the question takes several", () => {
  const one = drawn(ASK, ["Spaces"]);
  one.press(0);
  const several = drawn({ ...ASK, many: true }, ["Spaces"]);
  several.press(0);
  several.press(1);
  const off = drawn(ASK, [], true);
  off.press(0);
  expect([one.onPick, several.onPick, off.onPick]).toEqual([
    [["Tabs"]],
    [["Tabs", "Spaces"], []],
    [],
  ]);
});

it("takes back the one picked by a second press of it or a space, but not by the end of a double click", () => {
  const { element, inputs, onPick, press } = drawn(ASK, ["Spaces"]);
  const [, spaces] = inputs;
  const send = (event: Event) =>
    act(() => {
      spaces?.dispatchEvent(event);
    });
  const kinds = { bubbles: true, cancelable: true };
  send(new MouseEvent("click", { ...kinds, detail: 2 }));
  const afterDouble = onPick.length;
  press(1);
  send(new KeyboardEvent("keydown", { ...kinds, key: " " }));
  const hint = element.querySelector("[hidden]");
  expect([afterDouble, onPick]).toEqual([0, [[], []]]);
  expect(inputs.map((input) => input.getAttribute("aria-describedby"))).toEqual([null, hint?.id]);
  expect(hint?.textContent).toBe("Press it again to take it back.");
});

it("is a list to read, with nothing to pick, where the answer isn't taken here", () => {
  const element = document.createElement("div");
  const list = createElement(Choices, {
    ask: ASK,
    name: "Tabs or spaces?",
    picks: [],
    isShown: true,
    isDisabled: true,
    onPick: () => undefined,
  });
  act(() => createRoot(element).render(list));
  expect([
    element.querySelector("ul")?.getAttribute("aria-label"),
    [...element.querySelectorAll("li")].map((item) => item.textContent),
    element.querySelector("input"),
  ]).toEqual(["Tabs or spaces?", ["TabsRecommended<b>as</b> now", "Spaces"], null]);
});
