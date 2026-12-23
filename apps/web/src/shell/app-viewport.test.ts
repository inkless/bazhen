// @vitest-environment happy-dom
import { act, createElement } from "react";
import { createRoot } from "react-dom/client";
import { expect, it } from "vitest";
import { useAppViewport } from "./app-viewport.ts";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

function Page() {
  useAppViewport();
  return null;
}

/** What a phone's window shows above its soft keyboard. */
const SHOWN = {
  height: 400,
  offsetTop: 0,
  scale: 1,
  addEventListener: () => undefined,
  removeEventListener: () => undefined,
};

const height = () => document.documentElement.style.getPropertyValue("--app-height");

it("sizes the page to what the window shows while drawn, and lets it go after", () => {
  Object.defineProperty(window, "visualViewport", { configurable: true, value: SHOWN });
  const root = createRoot(document.createElement("div"));
  act(() => root.render(createElement(Page)));
  const drawn = height();
  act(() => root.unmount());
  expect([drawn, height()]).toEqual(["400px", ""]);
});
