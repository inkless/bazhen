// @vitest-environment happy-dom
import { act, createElement, createRef } from "react";
import { createRoot } from "react-dom/client";
import { expect, it } from "vitest";
import { DetailsButton, DetailsContext, type DetailsDoor } from "./DetailsButton.tsx";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

/** The button's text under `door`, once pressed. */
function pressed(door: DetailsDoor | null) {
  const box = document.createElement("div");
  const root = createRoot(box);
  act(() =>
    root.render(createElement(DetailsContext, { value: door }, createElement(DetailsButton))),
  );
  act(() => box.querySelector("button")?.click());
  const text = box.textContent;
  act(() => root.unmount());
  return text;
}

it("opens Details where the screen is the way to them, and is nothing elsewhere", () => {
  let opened = 0;
  const door = { open: () => (opened += 1), button: createRef<HTMLButtonElement>() };
  expect([pressed(door), opened, pressed(null)]).toEqual(["Details", 1, ""]);
});
