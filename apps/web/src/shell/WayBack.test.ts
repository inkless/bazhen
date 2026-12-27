// @vitest-environment happy-dom
import { type ComponentProps, act, createElement } from "react";
import { createRoot } from "react-dom/client";
import { expect, it } from "vitest";
import { WayBack } from "./WayBack.tsx";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

it("leads to the page it names, in one press", () => {
  window.history.replaceState(null, "", "/tasks/LK-214");
  const element = document.body.appendChild(document.createElement("div"));
  const root = createRoot(element);
  const props: ComponentProps<typeof WayBack> = { to: { name: "tasks" }, children: "Tasks" };
  act(() => root.render(createElement(WayBack, props)));
  const link = element.querySelector("a");
  expect([link?.textContent, link?.getAttribute("href")]).toEqual(["Tasks", "/tasks"]);
  act(() => link?.click());
  expect(window.location.pathname).toBe("/tasks");
  act(() => root.unmount());
  element.remove();
});
