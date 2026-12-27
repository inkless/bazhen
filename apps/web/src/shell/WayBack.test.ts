// @vitest-environment happy-dom
import { type ComponentProps, type ReactElement, act, createElement } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, expect, it } from "vitest";
import { WayBack, WayBackButton } from "./WayBack.tsx";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

let unmount = () => {};
afterEach(() => unmount());

function draw(shown: ReactElement) {
  const element = document.body.appendChild(document.createElement("div"));
  const root = createRoot(element);
  act(() => root.render(shown));
  unmount = () => {
    act(() => root.unmount());
    element.remove();
  };
  return element;
}

it("leads to the page it names, in one press", () => {
  window.history.replaceState(null, "", "/tasks/LK-214");
  const props: ComponentProps<typeof WayBack> = { to: { name: "tasks" }, children: "Tasks" };
  const link = draw(createElement(WayBack, props)).querySelector("a");
  expect([link?.textContent, link?.getAttribute("href")]).toEqual(["Tasks", "/tasks"]);
  act(() => link?.click());
  expect(window.location.pathname).toBe("/tasks");
});

it("is a button where there is no page to lead to", () => {
  let presses = 0;
  const props = { onPress: () => (presses += 1), children: "Start an agent" };
  const element = draw(createElement(WayBackButton, props));
  const button = element.querySelector("button");
  act(() => button?.click());
  expect([element.querySelector("a"), button?.textContent, presses]).toEqual([
    null,
    "Start an agent",
    1,
  ]);
});
